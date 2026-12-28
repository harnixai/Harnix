//! A guest never submits a decision. Only the invoking task consumes its reply.
use super::{EngineCall, GateResult, PluginCalls, RunRecord};
use crate::kernel::{
    parts::wasm_target,
    refs::station_output,
    run::{Actor, Trigger},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

struct Pending {
    engine: Arc<dyn EngineCall>,
    method: String,
    request: Value,
    armed: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if self.armed {
            let engine = self.engine.clone();
            let method = self.method.clone();
            // A replacement installation must never receive the previous inputs.
            let request = json!({
                "phase":"cancel", "execution":self.request["execution"],
                "digest":self.request["digest"], "context":{"run":self.request["context"]["run"]}
            });
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(5), engine.call(&method, request)).await;
            });
        }
    }
}

fn context(run: &RunRecord, station: &str, task: Option<&str>) -> Result<Value, String> {
    let st = run.stations.get(station).ok_or("missing station")?;
    let current = task
        .map(|id| st.tasks.iter().find(|t| t.id == id).ok_or("missing task"))
        .transpose()?;
    let handin = current.and_then(|t| t.task_exit.as_ref());
    let outputs: serde_json::Map<String, Value> = run
        .def
        .stations
        .iter()
        .filter(|s| {
            (s.id != station || task.is_none()) && run.def.is_self_or_ancestor(&s.id, station)
        })
        .map(|s| (s.id.clone(), station_output(&run.def, run, &s.id)))
        .collect();
    Ok(
        json!({"run":run.id,"flow":run.flow,"definition":run.def_digest,"subject":run.subject,
        "inputs":run.inputs,"outputs":outputs,"project_root":run.project_root,
        "station":station,"round":st.round,"task":task,"item":current.map(|t|&t.item),
        "handin":handin.map(|h| h.seq),"output":handin.map(|h| &h.output),
        "attempt":current.map(|t|t.attempt),"retry":current.map(|t|t.manual_retries)}),
    )
}

impl PluginCalls {
    pub(super) async fn wasm_gate(
        &self,
        target: &str,
        run: &RunRecord,
        station: &str,
        task: Option<&str>,
    ) -> GateResult {
        match self.wasm(target, "flow_gate", run, station, task).await {
            Ok((value, audit))
                if value.get("pass").is_none()
                    && matches!(value["verdict"].as_str(), Some("pass" | "fail" | "error")) =>
            {
                match serde_json::from_value::<GateResult>(value) {
                    Ok(mut result) => {
                        if result.evidence.iter().any(|e| {
                            e.path.is_empty()
                                || e.path.contains(['\\', ':'])
                                || e.path.split('/').any(|p| matches!(p, "" | "." | ".."))
                                || e.sha256.len() != 64
                                || !e.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                        }) {
                            return GateResult::errored("invalid WASM evidence reference");
                        }
                        result.metrics.insert("harnix_wasm".into(), audit);
                        result
                    }
                    Err(e) => GateResult::errored(format!("invalid WASM verdict: {e}")),
                }
            }
            Ok(_) => GateResult::errored("missing WASM verdict"),
            Err(e) => GateResult::errored(e),
        }
    }

    pub(super) async fn wasm(
        &self,
        target: &str,
        role: &str,
        run: &RunRecord,
        station: &str,
        task: Option<&str>,
    ) -> Result<(Value, Value), String> {
        let (app, method) = wasm_target(target).ok_or("invalid WASM target")?;
        let owner = Trigger::manual(Actor::new("extension", app));
        if run.trigger != owner {
            return Err("WASM method belongs to another run owner".into());
        }
        let kernel = (self.kernel)().ok_or("Flow unavailable")?;
        let input = context(run, station, task)?;
        let check = || async {
            let live = kernel.record(&run.id).await.map_err(|e| e.to_string())?;
            if !live.is_active() || live.trigger != owner || context(&live, station, task)? != input
            {
                return Err("WASM execution cancelled or inputs changed".to_string());
            }
            Ok(())
        };
        let resolve = |verify: bool| {
            self.engine.call(
                "packages.flow",
                json!({
                    "app":app, "role":role, "method":method,
                    "project":run.project_root, "verify":verify
                }),
            )
        };
        let job = async {
            let trust = || async {
                if let Some(root) = &run.project_root {
                    let status = self
                        .engine
                        .call(
                            "engine.project.status",
                            json!({
                                "instance":super::FLOW_INSTANCE,"project_root":root
                            }),
                        )
                        .await
                        .map_err(|e| e.message)?;
                    if status["trust"] != "trusted" {
                        return Err("WASM project trust lost".to_string());
                    }
                }
                Ok(())
            };
            trust().await?;
            check().await?;
            let binding = resolve(true).await.map_err(|e| e.message)?;
            let execution = uuid::Uuid::new_v4().to_string();
            let mut request = json!({"execution":execution,"binding":binding,"target":target,"role":role,"context":input});
            let digest = format!("{:x}", Sha256::digest(request.to_string()));
            request["digest"] = json!(digest);
            request["phase"] = json!("start");
            let mut pending = Pending {
                engine: self.engine.clone(),
                method: format!("{app}.{method}"),
                request,
                armed: false,
            };
            loop {
                check().await?;
                pending.armed = true;
                let reply = self.engine.call(&pending.method, pending.request.clone());
                tokio::pin!(reply);
                let answer = loop {
                    tokio::select! {
                        result=&mut reply=>break result.map_err(|e|e.message)?,
                        _=sleep(Duration::from_millis(200))=>check().await?,
                    }
                };
                if answer["execution"] != execution || answer["digest"] != digest {
                    return Err("stale WASM reply".into());
                }
                match answer["state"].as_str() {
                    Some("done") if !answer["result"].is_null() => {
                        trust().await?;
                        if resolve(true).await.map_err(|e| e.message)? != binding {
                            return Err("WASM authorization changed".into());
                        }
                        check().await?;
                        pending.armed = false;
                        let audit = json!({"target":target,"version":binding["version"],"manifest":binding["manifest"],"execution":execution,"digest":digest});
                        tracing::info!(run=%run.id, station, %audit,"WASM result");
                        return Ok((answer["result"].clone(), audit));
                    }
                    Some("pending") => {
                        sleep(Duration::from_millis(200)).await;
                        trust().await?;
                        if resolve(false).await.map_err(|e| e.message)? != binding {
                            return Err("WASM authorization changed".into());
                        }
                        pending.request["phase"] = json!("poll");
                    }
                    _ => return Err("WASM job failed or returned no result".into()),
                }
            }
        };
        timeout(Duration::from_secs(300), job)
            .await
            .map_err(|_| "WASM job timed out")?
    }
}
