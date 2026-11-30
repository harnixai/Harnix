//! A daemon that may be let go while idle: what its link asks before each call.
//!
//! An extension process's engine sleeps with its process. The link the hub holds is still the one
//! [`DaemonLink`](crate::DaemonLink); with a [`WakeGate`] it wakes the daemon before a call that
//! needs it, and answers the session list from what was listed before it went, waking nothing.
//! The waking is in the calls themselves ([`waking`]), under every method, so a method added to
//! `EngineOps` later cannot go round it.

use std::sync::Arc;

use async_trait::async_trait;
use harnix_contract::RpcError;
use harnix_engine_link::ops::SessionInfo;
use serde_json::{json, Value};

use crate::translate::{Rpc, SESSION_LIST};

/// What wakes a daemon let go while idle, and keeps its list while it sleeps: the instance
/// layer's, for an adopted engine.
#[async_trait]
pub trait WakeGate: Send + Sync {
    /// Up for a call: woken first when it sleeps, or why it could not be.
    async fn awake(&self) -> Result<(), RpcError>;

    /// What it listed last, while it sleeps; `None` while it is up.
    fn asleep_list(&self) -> Option<Vec<SessionInfo>>;

    /// What it listed now: the answer once it sleeps.
    fn listed(&self, rows: &[SessionInfo]);
}

/// `rpc`, behind `gate` when there is one: every call wakes a sleeping daemon first but the
/// list, which is answered from what was listed while it sleeps.
pub(crate) fn waking(rpc: Arc<dyn Rpc>, gate: Option<Arc<dyn WakeGate>>) -> Arc<dyn Rpc> {
    match gate {
        Some(gate) => Arc::new(Waking { rpc, gate }),
        None => rpc,
    }
}

struct Waking {
    rpc: Arc<dyn Rpc>,
    gate: Arc<dyn WakeGate>,
}

#[async_trait]
impl Rpc for Waking {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        if method != SESSION_LIST {
            self.gate.awake().await?;
            return self.rpc.call(method, params).await;
        }
        if let Some(rows) = self.gate.asleep_list() {
            return Ok(json!({"sessions": rows.into_iter().map(SessionInfo::into_value).collect::<Vec<_>>()}));
        }
        let listed = self.rpc.call(method, params).await?;
        if let Some(Value::Array(rows)) = listed.get("sessions") {
            let rows: Vec<SessionInfo> = rows.iter().cloned().map(SessionInfo::new).collect();
            self.gate.listed(&rows);
        }
        Ok(listed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::*;

    struct Daemon(AtomicUsize);

    #[async_trait]
    impl Rpc for Daemon {
        async fn call(&self, _: &str, _: Value) -> Result<Value, RpcError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(json!({"sessions": [{"session_id": "s1"}]}))
        }
    }

    #[derive(Default)]
    struct Gate {
        woken: AtomicUsize,
        asleep: Mutex<Option<Vec<SessionInfo>>>,
        listed: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl WakeGate for Gate {
        async fn awake(&self) -> Result<(), RpcError> {
            self.woken.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn asleep_list(&self) -> Option<Vec<SessionInfo>> {
            self.asleep.lock().unwrap().clone()
        }
        fn listed(&self, rows: &[SessionInfo]) {
            self.listed.lock().unwrap().extend(rows.iter().map(|r| r.value()["session_id"].as_str().unwrap().to_string()));
        }
    }

    /// Whatever the method, a call wakes the daemon; the list does not, and is answered from what
    /// was kept while it sleeps.
    #[tokio::test]
    async fn every_call_but_the_list_wakes_a_sleeping_daemon() {
        let (daemon, gate) = (Arc::new(Daemon(AtomicUsize::new(0))), Arc::new(Gate::default()));
        let rpc = waking(daemon.clone(), Some(gate.clone()));
        rpc.call("session.get", json!({})).await.unwrap();
        rpc.call("a.method.nobody.forwarded", json!({})).await.unwrap();
        assert_eq!(gate.woken.load(Ordering::Relaxed), 2);

        rpc.call(SESSION_LIST, json!({})).await.unwrap();
        assert_eq!(gate.woken.load(Ordering::Relaxed), 2, "the list woke it");
        assert_eq!(*gate.listed.lock().unwrap(), ["s1"]);

        *gate.asleep.lock().unwrap() = Some(vec![SessionInfo::new(json!({"session_id": "kept"}))]);
        let before = daemon.0.load(Ordering::Relaxed);
        let listed = rpc.call(SESSION_LIST, json!({})).await.unwrap();
        assert_eq!(listed["sessions"][0]["session_id"], "kept");
        assert_eq!(daemon.0.load(Ordering::Relaxed), before, "the sleeping daemon was asked");
    }
}
