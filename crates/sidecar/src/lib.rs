//! A supervised, language-neutral JSON-RPC session. The product owns authorization;
//! the native program receives only framed requests and its selected working directory.
use harnix_supervise::{ChildSpec, SandboxSpec};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
    time::{timeout, Instant},
};

const FRAME: usize = 256 * 1024;
const MAX_PENDING: usize = 32;
const MAX_RESULTS: usize = 64;
type Answer = Result<Value, String>;
type Reply = oneshot::Sender<Answer>;
struct Command {
    action: String,
    params: Value,
    reply: Reply,
}

/// Host-assigned subscription identity, never a method name to invoke on the host.
pub struct Delivery {
    pub value: Value,
}
pub struct Session {
    tx: mpsc::Sender<Command>,
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

pub struct Launch {
    pub executable: PathBuf,
    pub project: PathBuf,
    pub writable: bool,
    pub unrestricted: bool,
    pub persistent: bool,
    pub label: String,
}

fn field<'a>(p: &'a Value, key: &str) -> Result<&'a str, String> {
    p[key]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("invalid {key}"))
}
fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Session {
    pub fn launch(
        options: Launch,
        initial: &Value,
    ) -> Result<(Self, mpsc::Receiver<Delivery>), String> {
        let mut state = State::default();
        if let Some(events) = initial.get("events") {
            let events = events.as_array().ok_or("expected an event list")?;
            for event in events {
                state.subscribe(&json!({"event":event}))?;
            }
        }
        let mut spec = ChildSpec::new(&options.executable)
            .env_clear()
            .own_session()
            .current_dir(&options.project)
            .envs([
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("LANG".into(), "en_US.UTF-8".into()),
            ]);
        if !options.unrestricted {
            let scope = SandboxSpec::new();
            spec = spec.sandbox(if options.writable {
                scope.read_write(&options.project)
            } else {
                scope.read_only(&options.project)
            });
        }
        let (child, mut input, output) = spec.spawn_stdio().map_err(|e| format!("spawn: {e}"))?;
        let (tx, mut rx) = mpsc::channel::<Command>(16);
        let (notify, events) = mpsc::channel(64);
        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        let (messages, mut frames) = mpsc::channel(8);
        let reader = tokio::spawn(async move {
            let mut stream = BufReader::new(output);
            loop {
                let mut buf = Vec::new();
                let Ok(n) = (&mut stream)
                    .take(FRAME as u64 + 1)
                    .read_until(b'\n', &mut buf)
                    .await
                else {
                    break;
                };
                if n == 0 || n > FRAME || !buf.ends_with(b"\n") {
                    break;
                }
                let Ok(frame) = serde_json::from_slice::<Value>(&buf) else {
                    break;
                };
                if frame["jsonrpc"] != "2.0" || messages.send(frame).await.is_err() {
                    break;
                }
            }
        });
        let task = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(100));
            let mut activity = Instant::now();
            let label = options.label;
            tracing::info!(%label, "sidecar started");
            loop {
                let frame = tokio::select! {
                    biased;
                    _=stopped.changed()=>break,
                    _=tick.tick()=>{
                        if state.pending.values().any(|p|Instant::now()>=p.deadline) {
                            state.fail("timeout");
                            break;
                        }
                        if state.subscriptions.is_empty() && state.pending.is_empty() && activity.elapsed()>Duration::from_secs(300) { break; }
                        continue
                    }
                    command=rx.recv()=>{
                        let Some(command)=command else {break};
                        activity=Instant::now();
                        match state.dispatch(command,&label) {
                            Some(f)=>f,
                            None=>continue,
                        }
                    }
                    message=frames.recv()=>{
                        let Some(message)=message else {break};
                        activity=Instant::now();
                        if !state.receive(message,&notify,&label){break}
                        if !options.persistent && state.pending.is_empty() && !state.results.is_empty(){break}
                        continue
                    }
                };
                let mut bytes = frame.to_string().into_bytes();
                bytes.push(b'\n');
                if bytes.len() > FRAME
                    || !matches!(
                        timeout(Duration::from_secs(2), input.write_all(&bytes)).await,
                        Ok(Ok(()))
                    )
                {
                    break;
                }
            }
            state.disconnected = true;
            state.fail("disconnected");
            drop(input);
            reader.abort();
            child.stop(Duration::from_millis(250)).await;
            tracing::info!(%label,"sidecar stopped");
            // Terminal results remain available after EOF, until the owner closes the session.
            if options.persistent {
                let _ = notify.try_send(Delivery {
                    value: json!({"event":"$disconnect","seq":state.seq+1}),
                });
                drop(notify);
                while !*stopped.borrow() {
                    let cmd = tokio::select! { _=stopped.changed()=>break, cmd=rx.recv()=>match cmd {Some(cmd)=>cmd,None=>break} };
                    if cmd.action == "status" {
                        state.dispatch(cmd, &label);
                    } else {
                        let _ = cmd.reply.send(Err("disconnected".into()));
                    }
                }
            }
        });
        Ok((Self { tx, stop, task }, events))
    }

    pub fn client(&self) -> Client {
        Client {
            tx: self.tx.clone(),
        }
    }
    pub async fn close(self) {
        let Self { tx, stop, task } = self;
        let _ = stop.send(true);
        drop(tx);
        let _ = task.await;
    }
}

pub struct Client {
    tx: mpsc::Sender<Command>,
}
impl Client {
    pub async fn call(&self, action: &str, params: Value) -> Answer {
        if params.to_string().len() > FRAME - 512 {
            return Err("request too large".into());
        }
        let (reply, result) = oneshot::channel();
        self.tx
            .try_send(Command {
                action: action.to_owned(),
                params,
                reply,
            })
            .map_err(|_| "busy or closed")?;
        result.await.map_err(|_| "disconnected".to_string())?
    }
}
struct Pending {
    deadline: Instant,
    reply: Option<Reply>,
}
#[derive(Default)]
struct State {
    subscriptions: BTreeMap<String, String>,
    pending: BTreeMap<String, Pending>,
    results: std::collections::VecDeque<(String, Value)>,
    seq: u64,
    dropped: u64,
    disconnected: bool,
}
impl State {
    fn subscribe(&mut self, p: &Value) -> Result<String, String> {
        let event = field(p, "event")?;
        if event.starts_with('$') || self.subscriptions.len() >= 64 {
            return Err("reserved event or subscription limit".into());
        }
        let id = new_id();
        self.subscriptions.insert(id.clone(), event.to_owned());
        Ok(id)
    }
    fn finish(&mut self, id: String, status: Value) {
        if let Some(pending) = self.pending.remove(&id) {
            if let Some(reply) = pending.reply {
                let _ = reply.send(Ok(status.clone()));
            }
            self.results.push_back((id, status));
            if self.results.len() > MAX_RESULTS {
                self.results.pop_front();
            }
        }
    }
    fn fail(&mut self, why: &str) {
        for id in self.pending.keys().cloned().collect::<Vec<_>>() {
            self.finish(id, json!({"state":why}));
        }
    }
    fn dispatch(&mut self, cmd: Command, label: &str) -> Option<Value> {
        let Command {
            action,
            params: p,
            reply,
        } = cmd;
        let mut reply = Some(reply);
        let mut frame = None;
        let answer = (|| -> Answer {
            match action.as_str() {
                "subscribe" => Ok(json!({"subscription":self.subscribe(&p)?})),
                "unsubscribe" => Ok(
                    json!({"removed":self.subscriptions.remove(field(&p,"subscription")?).is_some()}),
                ),
                "status" if p.get("request").is_none() => Ok(
                    json!({"connected":!self.disconnected,"subscriptions":self.subscriptions,"seq":self.seq,"dropped":self.dropped,"pending":self.pending.len()}),
                ),
                "status" => {
                    let id = field(&p, "request")?;
                    if self.pending.contains_key(id) {
                        return Ok(json!({"state":"running"}));
                    }
                    self.results
                        .iter()
                        .find(|(k, _)| k == id)
                        .map(|(_, v)| v.clone())
                        .ok_or("unknown or expired request".into())
                }
                "cancel" => {
                    let id = field(&p, "request")?;
                    if !self.pending.contains_key(id) {
                        return Err("request not running".into());
                    }
                    frame = Some(
                        json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}}),
                    );
                    self.finish(id.into(), json!({"state":"cancelled"}));
                    Ok(json!({"state":"cancelled"}))
                }
                "request" | "invoke" => {
                    let method = field(&p, "method")?;
                    if method.starts_with('$') || self.pending.len() >= MAX_PENDING {
                        return Err("reserved method or request limit".into());
                    }
                    let id = new_id();
                    let ms = p["timeout_ms"].as_u64().unwrap_or(30_000).clamp(1, 300_000);
                    tracing::info!(%label,%id,%method,"sidecar request");
                    frame =
                        Some(json!({"jsonrpc":"2.0","id":id,"method":method,"params":p["params"]}));
                    self.pending.insert(
                        id.clone(),
                        Pending {
                            deadline: Instant::now() + Duration::from_millis(ms),
                            reply: if action == "invoke" {
                                reply.take()
                            } else {
                                None
                            },
                        },
                    );
                    Ok(json!({"request":id}))
                }
                _ => Err("unsupported sidecar action".into()),
            }
        })();
        if let Some(reply) = reply {
            let _ = reply.send(answer);
        }
        frame
    }
    fn receive(&mut self, v: Value, out: &mpsc::Sender<Delivery>, label: &str) -> bool {
        if let Some(id) = v["id"].as_str() {
            if v.get("method").is_some() || v.get("error").is_some() == v.get("result").is_some() {
                return false;
            }
            let status = if v.get("error").is_some() {
                json!({"state":"failed","error":v["error"]})
            } else {
                json!({"state":"done","result":v["result"]})
            };
            tracing::info!(%label,%id,state=?status["state"],"sidecar reply");
            self.finish(id.into(), status);
            return true;
        }
        let Some(method) = v["method"].as_str() else {
            return false;
        };
        if v.get("id").is_some() || method.starts_with('$') {
            return false;
        }
        for (sub, _) in self
            .subscriptions
            .iter()
            .filter(|(_, event)| event.as_str() == method)
        {
            self.seq += 1;
            let value =
                json!({"event":method,"subscription":sub,"seq":self.seq,"params":v["params"]});
            if out.try_send(Delivery { value }).is_err() {
                self.dropped += 1;
            }
        }
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    fn fixture(
        script: &str,
        persistent: bool,
    ) -> (tempfile::TempDir, Session, mpsc::Receiver<Delivery>) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap();
        let executable = project.join("fixture");
        fs::write(&executable, script).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let (session, events) = Session::launch(
            Launch {
                executable,
                project,
                writable: false,
                unrestricted: true,
                persistent,
                label: "test".into(),
            },
            &json!({"events":["ready"]}),
        )
        .unwrap();
        (dir, session, events)
    }
    #[tokio::test]
    async fn unsolicited_notification_cancel_and_timeout() {
        let (_dir, session, mut events) = fixture(
            r#"#!/bin/sh
echo '{"jsonrpc":"2.0","method":"ready"}'
while read -r line; do :; done
"#,
            true,
        );
        let client = session.client();
        let event = timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap()
            .value;
        assert_eq!(event["event"], "ready");
        let removed = client.call("unsubscribe", event).await.unwrap();
        assert_eq!(removed["removed"], true);
        let request = client
            .call("request", json!({"method":"wait"}))
            .await
            .unwrap();
        client.call("cancel", request.clone()).await.unwrap();
        assert_eq!(
            client.call("status", request).await.unwrap()["state"],
            "cancelled"
        );
        assert_eq!(
            client
                .call("invoke", json!({"method":"wait","timeout_ms":30}))
                .await
                .unwrap()["state"],
            "timeout"
        );
        assert_eq!(events.recv().await.unwrap().value["event"], "$disconnect");
        session.close().await;
    }
    #[tokio::test]
    async fn oneshot_receives_project_and_minimal_environment() {
        let (dir, session, _) = fixture(
            r#"#!/bin/sh
read -r line
id=$(echo "$line" | /usr/bin/sed 's/.*"id":"\([^"]*\)".*/\1/')
printf '{"jsonrpc":"2.0","id":"%s","result":["%s","%s"]}\n' "$id" "$PWD" "$CARGO_MANIFEST_DIR"
"#,
            false,
        );
        let result = session
            .client()
            .call("invoke", json!({"method":"get"}))
            .await
            .unwrap();
        assert_eq!(
            result["result"],
            json!([dir.path().canonicalize().unwrap(), ""])
        );
        session.close().await;
    }
    #[tokio::test]
    async fn malformed_reply_fails_pending() {
        let (_dir, session, _) = fixture("#!/bin/sh\nread -r line\necho broken\n", true);
        let client = session.client();
        assert!(client
            .call("invoke", json!({"method":"m","params":"a".repeat(FRAME)}))
            .await
            .is_err());
        assert_eq!(
            client.call("invoke", json!({"method":"m"})).await.unwrap()["state"],
            "disconnected"
        );
        session.close().await;
    }
    #[test]
    fn overflows_are_counted_and_unregistered_events_ignored() {
        let (tx, _rx) = mpsc::channel(1);
        let mut state = State::default();
        let v = json!({"method":"tick"});
        assert!(state.receive(v.clone(), &tx, "demo"));
        assert_eq!(state.seq, 0);
        state.subscribe(&json!({"event":"tick"})).unwrap();
        for _ in 0..3 {
            assert!(state.receive(v.clone(), &tx, "demo"));
        }
        assert_eq!((state.seq, state.dropped), (3, 2));
        assert!(!state.receive(json!({"method":"spoof","id":1}), &tx, "demo"));
    }
}
