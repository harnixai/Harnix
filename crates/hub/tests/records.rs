//! The record the hub makes of each turn as it settles, and of each task as it finishes: what an
//! observer of sessions is fed (`Hub::records`), before any watcher hears the turn settled.
//!
//! The link is a fake that runs a turn until the test says how it ended, and routes the events the
//! test sends it in order, a mark among them.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use harnix_contract::wire::SessionRecord;
use harnix_contract::{codes, Frame, FrameSink, RpcError, Subject};
use harnix_engine_link::events::{Completion, DaemonEventKind, EngineEvent, SessionEventKind, TaskEnd};
use harnix_engine_link::link::{EngineControl, EngineIdentity, EngineLink, EventReceiver, InstanceCarrier, LinkStatus};
use harnix_engine_link::ops::{Answer, EngineOps, Entry, HistoryPage, Said, SessionCreated, SessionInfo, SessionSetup, Subscribed, Tasks, TurnInput};
use harnix_hub::{Hub, HubCell, HubConfig, HubRow, Spaces};
use harnix_kernel::{CallContext, Handler, InstanceBook, InstanceObserver, InstanceTrust, Listed, Rpc};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

mod engine_table;

struct FakeLink {
    events: Mutex<Option<EventReceiver>>,
    tx: mpsc::Sender<EngineEvent>,
    status: watch::Sender<LinkStatus>,
    /// How the next turn ends: `run_turn` waits for it.
    ends: Mutex<Option<oneshot::Receiver<Answer<Value>>>>,
    /// What was filed in the session's log.
    appended: Mutex<Vec<Entry>>,
}

impl FakeLink {
    fn new() -> Arc<Self> {
        let (tx, rx) = mpsc::channel(1024);
        let (status, _) = watch::channel(LinkStatus::Ready);
        Arc::new(Self { events: Mutex::new(Some(rx)), tx, status, ends: Mutex::new(None), appended: Mutex::default() })
    }

    /// The next turn runs until the sender is given its end.
    fn next_turn(&self) -> oneshot::Sender<Answer<Value>> {
        let (tx, rx) = oneshot::channel();
        *self.ends.lock().unwrap() = Some(rx);
        tx
    }

    async fn say(&self, turn_id: &str, kind: SessionEventKind) {
        let event = EngineEvent::Session { session: "s1".into(), turn_id: turn_id.into(), kind, event: json!({"kind": "x"}) };
        self.tx.send(event).await.unwrap();
    }

    async fn daemon(&self, kind: DaemonEventKind) {
        self.tx.send(EngineEvent::Daemon { kind, event: json!({"kind": "x"}) }).await.unwrap();
    }
}

#[async_trait::async_trait]
impl EngineControl for FakeLink {
    fn status(&self) -> watch::Receiver<LinkStatus> {
        self.status.subscribe()
    }
    fn identity(&self) -> EngineIdentity {
        EngineIdentity::default()
    }
    fn carrier(&self) -> InstanceCarrier {
        InstanceCarrier::Adopted
    }
    async fn reload_settings(&self) -> Result<(), RpcError> {
        Ok(())
    }
    async fn shutdown(&self) {}
}

#[async_trait::async_trait]
impl EngineLink for FakeLink {
    fn ops(&self) -> &dyn EngineOps {
        self
    }
    fn take_events(&self) -> Option<EventReceiver> {
        self.events.lock().unwrap().take()
    }
    async fn mark(&self, id: u64) {
        let _ = self.tx.send(EngineEvent::Barrier { id }).await;
    }
}

#[async_trait::async_trait]
impl EngineOps for FakeLink {
    async fn create(&self, _: Value, _: SessionSetup) -> Answer<SessionCreated> {
        Ok(SessionCreated::new(json!({"session_id": "s1"})))
    }
    async fn get(&self, session: &str) -> Answer<SessionInfo> {
        Ok(SessionInfo::new(json!({"session_id": session, "turn_state": "idle", "project_root": "/work/repo"})))
    }
    async fn list(&self) -> Answer<Vec<SessionInfo>> {
        Ok(Vec::new())
    }
    async fn subscribe(&self, _: &str) -> Answer<Option<Subscribed>> {
        Ok(Some(Subscribed::new(Some(0), Vec::new())))
    }
    async fn resume(&self, _: &str, _: &SessionInfo) -> Answer<()> {
        Ok(())
    }
    async fn history_len(&self, _: &str) -> Answer<u64> {
        Ok(0)
    }
    async fn transcript(&self, _: &str, _: usize) -> Answer<Vec<Said>> {
        Ok(Vec::new())
    }
    async fn history(&self, _: &str, _: u64, _: usize) -> Answer<HistoryPage> {
        Ok(HistoryPage::default())
    }
    async fn tasks(&self, _: &str) -> Answer<Tasks> {
        Ok(Tasks::new(json!({"tasks": []}), Default::default()))
    }
    async fn run_turn(&self, _: &str, _: TurnInput) -> Answer<Value> {
        let end = self.ends.lock().unwrap().take();
        match end {
            Some(end) => end.await.unwrap_or_else(|_| Ok(json!({}))),
            None => Ok(json!({})),
        }
    }
    async fn interrupt(&self, _: &str) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn close(&self, _: Value, _: bool) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn fork(&self, _: Value) -> Answer<SessionCreated> {
        Ok(SessionCreated::new(json!({"session_id": "s2"})))
    }
    async fn append_entry(&self, _: &str, entry: Entry) -> Answer<Value> {
        self.appended.lock().unwrap().push(entry);
        Ok(json!({}))
    }
    async fn respond(&self, _: Value) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn rename(&self, _: &str, _: &str) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn set_model(&self, _: &str, _: &harnix_contract::wire::ModelChoice) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn set_prompt(&self, _: &str, _: Option<Option<Vec<harnix_engine_link::AppendBlock>>>, _: Option<Option<String>>) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn set_skill_dirs(&self, _: &str, _: &[std::path::PathBuf]) -> Answer<Value> {
        Ok(json!({}))
    }
    async fn passthrough(&self, _: &str, _: Value) -> Answer<Value> {
        Ok(json!({}))
    }
}

struct Book;

#[async_trait::async_trait]
impl InstanceBook for Book {
    fn listed(&self, id: &str) -> Option<Listed> {
        (id == "main").then(|| Listed { id: id.into(), spaces: Vec::new(), extension: None })
    }
    fn all(&self) -> Vec<Listed> {
        self.listed("main").into_iter().collect()
    }
    async fn ensure_for_space(&self, _: &str, _: &str, _: &str) -> Rpc<()> {
        Ok(())
    }
    fn flooding(&self, _: &str, _: u32) {}
}

/// Every frame a client was sent, and how many records had been made when each came.
struct Sink {
    frames: Mutex<Vec<Value>>,
    records: Mutex<broadcast::Receiver<Arc<SessionRecord>>>,
    /// For each `harnix.turn_settled`, whether its turn's record was already out.
    recorded_first: Mutex<Vec<bool>>,
}

#[async_trait::async_trait]
impl FrameSink for Sink {
    async fn deliver(&self, frame: Frame) -> bool {
        let frame: Value = serde_json::from_str(&frame.payload).unwrap_or(Value::Null);
        if frame["method"] == "harnix.turn_settled" {
            let turn = frame["params"]["turn_id"].as_str().unwrap_or("").to_string();
            let mut records = self.records.lock().unwrap();
            let mut seen = false;
            while let Ok(record) = records.try_recv() {
                seen |= matches!(&*record, SessionRecord::Turn(t) if t.turn_id == turn);
            }
            self.recorded_first.lock().unwrap().push(seen);
        }
        self.frames.lock().unwrap().push(frame);
        true
    }
}

struct Rig {
    hub: Arc<Hub>,
    link: Arc<FakeLink>,
    send: Arc<dyn Handler>,
    attach: Arc<dyn Handler>,
    records: broadcast::Receiver<Arc<SessionRecord>>,
    _dir: tempfile::TempDir,
}

impl Rig {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let spaces = Spaces::load(dir.path().join("spaces.json"), Vec::new(), Default::default()).unwrap();
        let hub = Hub::new(HubConfig { instances: Arc::new(Book), spaces, turns: Default::default(), engine_rows: engine_table::TABLE });
        let cell = HubCell::default();
        let row = |want: &str| {
            Hub::rows(&cell, engine_table::TABLE)
                .into_iter()
                .find_map(|row| match row {
                    HubRow::Method { name, handler: Some(h), .. } if name == want => Some(h),
                    _ => None,
                })
                .unwrap()
        };
        let (send, attach) = (row("harnix.session.send"), row("harnix.session.attach"));
        let _ = cell.set(hub.clone());
        let link = FakeLink::new();
        hub.added("main", link.clone(), InstanceTrust::Product).await;
        let records = hub.records();
        Self { hub, link, send, attach, records, _dir: dir }
    }

    /// A device watching `s1`.
    async fn watcher(&self) -> (Arc<Sink>, CallContext) {
        let sink = Arc::new(Sink { frames: Mutex::default(), records: Mutex::new(self.hub.records()), recorded_first: Mutex::default() });
        let client = self.hub.add_client(sink.clone()).await;
        let cx = CallContext::root(Subject::device("d"), Some(client));
        self.attach.call(cx.clone(), json!({"session_id": "s1"})).await.unwrap();
        (sink, cx)
    }

    async fn record(&mut self) -> SessionRecord {
        let got = tokio::time::timeout(Duration::from_secs(10), self.records.recv()).await;
        (*got.expect("no record came").unwrap()).clone()
    }
}

fn usage(input: u64) -> Value {
    json!({"input_tokens": input, "output_tokens": 1})
}

fn tokens(input: u64) -> Option<harnix_contract::Tokens> {
    Some(harnix_contract::Tokens { input, output: 1, ..Default::default() })
}

/// A person's turn, start to end: its steps and tools as they went by, the engine's totals, where
/// it ran — and its record is out before its watchers hear it settled.
#[tokio::test]
async fn a_settled_turn_is_recorded_before_it_is_told_settled() {
    let mut rig = Rig::new().await;
    let (sink, cx) = rig.watcher().await;
    let end = rig.link.next_turn();
    let sent = rig.send.call(cx, json!({"session_id": "s1", "message": "hi"})).await.unwrap();
    let turn = sent["turn_id"].as_str().unwrap().to_string();
    let link = &rig.link;
    link.say(&turn, SessionEventKind::StepStarted { step: 0 }).await;
    link.say(&turn, SessionEventKind::ToolCall { id: "a".into(), name: "Read".into() }).await;
    link.say(&turn, SessionEventKind::ToolResult { id: "a".into(), is_error: false, wrote: Vec::new() }).await;
    link.say(&turn, SessionEventKind::StepEnded { step: 0, usage: usage(5), provider: Some("p".into()), model: Some("m".into()) }).await;
    link.say(&turn, SessionEventKind::Compacted { tokens_before: Some(10), tokens_after: Some(4) }).await;
    let complete = Completion::new(json!("end_turn"), usage(5))
        .with_counts(Some(1), Some(1))
        .with_usage_breakdown(Some(json!({"own": usage(5), "side": {}, "delegates": {}})))
        .with_context_tokens(Some(99));
    link.say(&turn, SessionEventKind::TurnComplete(complete)).await;
    end.send(Ok(json!({"name": null}))).unwrap();

    let SessionRecord::Turn(record) = rig.record().await else { panic!("not a turn's") };
    assert_eq!((record.instance.as_str(), record.session_id.as_str(), record.turn_id.as_str()), ("main", "s1", turn.as_str()));
    assert_eq!(record.origin.as_deref(), Some("device"));
    assert_eq!(record.project_root.as_deref(), Some("/work/repo"));
    assert_eq!(record.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!((record.api_calls, record.tool_calls, record.context_tokens), (Some(1), Some(1), Some(99)));
    assert_eq!(record.steps.len(), 1);
    assert_eq!((record.tools[0].name.as_str(), record.tools[0].is_error), ("Read", Some(false)));
    assert_eq!(record.compactions.len(), 1);
    assert!(record.started_ms.is_some_and(|s| s <= record.ended_ms));
    assert!(!record.partial && record.error.is_none());

    let waited = tokio::time::timeout(Duration::from_secs(10), async {
        while sink.recorded_first.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "the turn was never told settled");
    assert_eq!(*sink.recorded_first.lock().unwrap(), [true], "the record came after the frame");
    let settled = sink.frames.lock().unwrap().iter().find(|f| f["method"] == "harnix.turn_settled").cloned().unwrap();
    assert_eq!(settled["params"]["outcome"]["usage_breakdown"]["own"], usage(5));
}

/// A turn whose link went away mid-way is settled when the engine says it completed: its record
/// says it was not heard whole.
#[tokio::test]
async fn a_turn_whose_link_went_away_is_recorded_partial() {
    let mut rig = Rig::new().await;
    let (_sink, cx) = rig.watcher().await;
    let end = rig.link.next_turn();
    let sent = rig.send.call(cx, json!({"session_id": "s1", "message": "hi"})).await.unwrap();
    let turn = sent["turn_id"].as_str().unwrap().to_string();
    rig.link.say(&turn, SessionEventKind::StepStarted { step: 0 }).await;
    end.send(Err(RpcError::new(codes::INSTANCE_UNAVAILABLE, "gone"))).unwrap();
    // The loop lets the turn go to whoever says it ended; then the engine does.
    tokio::time::sleep(Duration::from_millis(200)).await;
    rig.link
        .daemon(DaemonEventKind::TurnCompleted { session: "s1".into(), turn_id: turn.clone(), initiator: json!("client") })
        .await;
    let SessionRecord::Turn(record) = rig.record().await else { panic!("not a turn's") };
    assert_eq!(record.turn_id, turn);
    assert!(record.partial, "{record:?}");
    assert_eq!(record.origin.as_deref(), Some("device"), "who sent it is still known");
}

/// A turn the engine started (a schedule's) is recorded too, on behalf of nobody here; one that
/// failed says how, as a watcher was told.
#[tokio::test]
async fn a_turn_the_engine_started_is_recorded_without_an_origin() {
    let mut rig = Rig::new().await;
    let (_sink, _cx) = rig.watcher().await;
    let link = &rig.link;
    link.daemon(DaemonEventKind::TurnStarted { session: "s1".into(), turn_id: "e1".into() }).await;
    link.say("e1", SessionEventKind::StepStarted { step: 0 }).await;
    link.say("e1", SessionEventKind::StepEnded { step: 0, usage: usage(3), provider: None, model: None }).await;
    link.say("e1", SessionEventKind::TurnFailed { kind: "rate_limited".into() }).await;
    link.daemon(DaemonEventKind::TurnCompleted { session: "s1".into(), turn_id: "e1".into(), initiator: json!("schedule") }).await;
    let SessionRecord::Turn(record) = rig.record().await else { panic!("not a turn's") };
    assert_eq!(record.turn_id, "e1");
    assert_eq!((record.origin, record.initiator.as_deref()), (None, Some("schedule")));
    assert_eq!(record.error.and_then(|e| e.kind).as_deref(), Some("rate_limited"));
    assert_eq!(record.usage, tokens(3), "what its calls used, with no completion to say");
    assert_eq!(record.usage_raw, Some(usage(3)));
    assert!(!record.partial);
}

/// A task that finished is recorded on its own, belonging to no turn.
#[tokio::test]
async fn a_finished_task_is_recorded() {
    let mut rig = Rig::new().await;
    let (_sink, _cx) = rig.watcher().await;
    let end = TaskEnd::new("agent", "done").usage(usage(8), Some(1200)).started_by(Some("tu1".into())).served(Some("p".into()), Some("m".into()));
    let kind = SessionEventKind::Task { task_id: "k1".into(), started: false, session: Some("sub".into()), live: false, ended: Some(end) };
    rig.link.say("", kind).await;
    let SessionRecord::Task(record) = rig.record().await else { panic!("not a task's") };
    assert_eq!((record.task_id.as_str(), record.kind.as_str(), record.status.as_str()), ("k1", "agent", "done"));
    assert_eq!((record.agent_session.as_deref(), record.tool_use_id.as_deref()), (Some("sub"), Some("tu1")));
    assert_eq!((record.ms, record.usage, record.usage_raw), (Some(1200), tokens(8), Some(usage(8))));
}

/// A memory extraction after a turn is recorded as a task of its own: what it used is in no turn's
/// record, and no tool call started it.
#[tokio::test]
async fn a_memory_extraction_is_recorded_as_a_task_no_turn_started() {
    let mut rig = Rig::new().await;
    let (_sink, _cx) = rig.watcher().await;
    let end = TaskEnd::new("memory", "saved").usage(usage(5), None).served(Some("p".into()), Some("m".into()));
    rig.link.say("", SessionEventKind::MemoryExtracted { id: "memory:t1".into(), ended: end }).await;
    let SessionRecord::Task(record) = rig.record().await else { panic!("not a task's") };
    assert_eq!((record.task_id.as_str(), record.kind.as_str(), record.status.as_str()), ("memory:t1", "memory", "saved"));
    assert_eq!((record.tool_use_id, record.agent_session), (None, None));
    assert_eq!((record.provider.as_deref(), record.model.as_deref(), record.usage), (Some("p"), Some("m"), tokens(5)));
}

/// What the link decided by itself in a turn is filed in the session's log when the turn settles,
/// before its record is out: the trajectory reads it there once the hub's buffer has let it go, or
/// after a restart. A turn with none files nothing.
#[tokio::test]
async fn a_turns_decisions_are_filed_in_the_sessions_log() {
    use harnix_contract::wire::{HostDecision, HostDecisionKind as K, HostOutcome as O};
    let mut rig = Rig::new().await;
    let (_sink, cx) = rig.watcher().await;
    let end = rig.link.next_turn();
    let sent = rig.send.call(cx.clone(), json!({"session_id": "s1", "message": "hi"})).await.unwrap();
    let turn = sent["turn_id"].as_str().unwrap().to_string();
    let said = [
        HostDecision::new(K::Permit, "flow", O::Allow, 1).for_call("u1"),
        HostDecision::new(K::Hook, "guard", O::Block, 12).for_call("u2").because("not here"),
    ];
    for d in &said {
        rig.link.say(&turn, SessionEventKind::HostDecided(d.clone())).await;
    }
    rig.link.say(&turn, SessionEventKind::TurnComplete(Completion::new(json!("end_turn"), usage(1)))).await;
    end.send(Ok(json!({}))).unwrap();
    let SessionRecord::Turn(record) = rig.record().await else { panic!("not a turn's") };
    assert_eq!(record.decisions, said);
    let filed: Vec<(String, String, Value)> = rig.link.appended.lock().unwrap().iter().map(|e| (e.ns.clone(), e.event.clone(), e.payload.clone())).collect();
    assert_eq!(filed, [("harnix.decisions".to_string(), "turn".to_string(), json!({"turn_id": turn, "decisions": said}))]);

    let end = rig.link.next_turn();
    let sent = rig.send.call(cx, json!({"session_id": "s1", "message": "again"})).await.unwrap();
    let turn = sent["turn_id"].as_str().unwrap().to_string();
    rig.link.say(&turn, SessionEventKind::TurnComplete(Completion::new(json!("end_turn"), usage(1)))).await;
    end.send(Ok(json!({}))).unwrap();
    rig.record().await;
    assert_eq!(rig.link.appended.lock().unwrap().len(), 1, "a turn without decisions files none");
}
