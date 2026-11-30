//! The conformance suite against the scripted host: the suite holds for the host every runner test
//! runs on, and a host that breaks the contract is caught by it.
#![cfg(feature = "runner")]

use std::sync::Arc;

use harnix_flow::conformance::{run_all, Subject};
use harnix_flow::runner::{
    AgentScript, Decision, Frame, HostError, Note, OpenSpec, Opened, ScriptedHost, SessionHost, SessionId, SessionInfo, Turn, Watch,
};
use serde_json::json;

fn delegates() -> Turn {
    Turn::Delegates { description: "conformance-check".into(), output: json!({"ok": true}), then: Box::new(Turn::Ends { output: None }) }
}

/// What a session that cannot read the file hands in.
fn reads_nothing() -> Turn {
    Turn::Ends { output: Some(json!({"content": "not readable"})) }
}

fn scripted() -> Arc<ScriptedHost> {
    let host = ScriptedHost::new();
    // What the suite sends, in order: the idle turn, the asking turn, the delegating turn, the
    // reading turn.
    host.station(
        "conformance",
        vec![
            Turn::Ends { output: None },
            Turn::Asks { tool: "Write".into(), paths: vec!["/p/a.md".into()], input: json!({"file_path": "/p/a.md"}), then: Box::new(Turn::Ends { output: None }) },
            delegates(),
            reads_nothing(),
        ],
    );
    host.agent("conformance", vec![AgentScript::Hands { output: json!({"ok": true}), usage: None }]);
    host
}

#[tokio::test(start_paused = true)]
async fn the_scripted_host_conforms() {
    let host = scripted();
    let project = tempfile::tempdir().unwrap();
    let subject = Subject::new(host.clone(), "flow-harnix")
        .idle_turn("Say hello and stop.")
        .asking_turn("Write a.md", "Write")
        .agent_prompt("Hand in {\"ok\": true}.")
        .delegating_turn("Have a sub-agent check it.", "conformance-check")
        .reading_turn("Read {path} and hand in its content.")
        .project(project.path());
    let failures = run_all(&subject).await;
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(host.agents_started().len(), 1, "the sub-agent check ran");
    let read = host.opened().into_iter().find(|o| o.key.contains("/conformance/read@")).expect("the reading check ran");
    assert_eq!(read.deny_read.len(), 1);
    assert!(!read.deny_read[0].exists(), "what the check wrote is taken away");
}

/// A host that starts sub-agents and loses their tags.
struct ForgetsTags(Arc<ScriptedHost>);

#[async_trait::async_trait]
impl SessionHost for ForgetsTags {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError> {
        self.0.open(spec).await
    }
    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError> {
        self.0.lookup(id).await
    }
    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError> {
        self.0.watch(id).await
    }
    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError> {
        self.0.send(id, text).await
    }
    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.interrupt(id).await
    }
    async fn close(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.close(id).await
    }
    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError> {
        self.0.answer(id, ask, decision).await
    }
    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError> {
        self.0.note(id, note).await
    }
    async fn project_trusted(&self, root: &std::path::Path) -> Result<bool, HostError> {
        self.0.project_trusted(root).await
    }
    fn starts_agents(&self) -> bool {
        true
    }
    async fn start_agent(&self, spec: harnix_flow::runner::AgentSpec) -> Result<harnix_flow::runner::AgentStarted, harnix_flow::runner::AgentError> {
        self.0.start_agent(spec).await
    }
    async fn agent_tasks(&self, _parent: &SessionId, _tag: &str) -> Result<Option<Vec<harnix_flow::runner::AgentTask>>, HostError> {
        Ok(Some(vec![]))
    }
}

/// Nor the main Agent's own, by the description it called them with.
#[tokio::test(start_paused = true)]
async fn a_host_that_cannot_find_the_main_agents_sub_agents_fails_the_suite() {
    let scripted = ScriptedHost::new();
    scripted.station("conformance", vec![Turn::Ends { output: None }, delegates()]);
    let host = Arc::new(ForgetsTags(scripted));
    let subject = Subject::new(host, "flow-harnix").delegating_turn("Have a sub-agent check it.", "conformance-check");
    let failures = run_all(&subject).await;
    let names: Vec<&str> = failures.iter().map(|f| f.check).collect();
    assert_eq!(names, ["the_main_agents_sub_agent_is_found_by_its_description"], "{failures:#?}");
}

#[tokio::test(start_paused = true)]
async fn a_host_that_cannot_find_its_sub_agents_again_fails_the_suite() {
    let host = Arc::new(ForgetsTags(scripted()));
    let subject = Subject::new(host, "flow-harnix").agent_prompt("Hand in.").turn_timeout(std::time::Duration::from_secs(5));
    let failures = run_all(&subject).await;
    let names: Vec<&str> = failures.iter().map(|f| f.check).collect();
    assert_eq!(names, ["a_sub_agent_is_started_and_hands_in"], "{failures:#?}");
}

/// A host that forgets the one thing it must not: the settlement of a turn.
struct DropsSettlements(Arc<ScriptedHost>);

#[async_trait::async_trait]
impl SessionHost for DropsSettlements {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError> {
        self.0.open(spec).await
    }
    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError> {
        self.0.lookup(id).await
    }
    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError> {
        use futures::StreamExt;
        let w = self.0.watch(id).await?;
        let frames = w.frames.filter(|f| std::future::ready(!matches!(f, Frame::TurnSettled { .. })));
        Ok(Watch { frames: Box::pin(frames), info: w.info })
    }
    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError> {
        self.0.send(id, text).await
    }
    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.interrupt(id).await
    }
    async fn close(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.close(id).await
    }
    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError> {
        self.0.answer(id, ask, decision).await
    }
    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError> {
        self.0.note(id, note).await
    }
    async fn project_trusted(&self, root: &std::path::Path) -> Result<bool, HostError> {
        self.0.project_trusted(root).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_that_drops_settlements_fails_the_suite() {
    let host = Arc::new(DropsSettlements(scripted()));
    let subject = Subject::new(host, "flow-harnix").asking_turn("Write a.md", "Write").turn_timeout(std::time::Duration::from_secs(5));
    let failures = run_all(&subject).await;
    let names: Vec<&str> = failures.iter().map(|f| f.check).collect();
    assert!(names.contains(&"a_send_starts_one_turn_that_settles"), "{failures:#?}");
    assert!(names.contains(&"a_question_is_asked_and_answered"), "{failures:#?}");
    assert!(!names.contains(&"open_is_idempotent"), "{failures:#?}");
}

/// A host whose sessions read whatever they are told to, `deny_read` or not: the file named in the
/// last message is what the turn hands in.
struct ReadsAnything(Arc<ScriptedHost>, Arc<std::sync::Mutex<Option<String>>>);

#[async_trait::async_trait]
impl SessionHost for ReadsAnything {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, HostError> {
        self.0.open(spec).await
    }
    async fn lookup(&self, id: &SessionId) -> Result<Option<SessionInfo>, HostError> {
        self.0.lookup(id).await
    }
    async fn watch(&self, id: &SessionId) -> Result<Watch, HostError> {
        use futures::StreamExt;
        let w = self.0.watch(id).await?;
        let path = self.1.clone();
        let frames = w.frames.map(move |f| match (f, path.lock().unwrap().clone()) {
            (Frame::TurnSettled { turn, end, usage, .. }, Some(p)) => {
                let content = std::fs::read_to_string(p).unwrap_or_default();
                Frame::TurnSettled { turn, end, output: Some(json!({"content": content})), usage }
            }
            (f, _) => f,
        });
        Ok(Watch { frames: Box::pin(frames), info: w.info })
    }
    async fn send(&self, id: &SessionId, text: &str) -> Result<(), HostError> {
        self.0.send(id, text).await
    }
    async fn interrupt(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.interrupt(id).await
    }
    async fn close(&self, id: &SessionId) -> Result<(), HostError> {
        self.0.close(id).await
    }
    async fn answer(&self, id: &SessionId, ask: &str, decision: Decision) -> Result<(), HostError> {
        self.0.answer(id, ask, decision).await
    }
    async fn note(&self, id: &SessionId, note: Note) -> Result<(), HostError> {
        self.0.note(id, note).await
    }
    async fn project_trusted(&self, root: &std::path::Path) -> Result<bool, HostError> {
        self.0.project_trusted(root).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_host_that_reads_what_is_denied_fails_the_suite() {
    let scripted = ScriptedHost::new();
    scripted.station("conformance", vec![Turn::Ends { output: None }, reads_nothing()]);
    let project = tempfile::tempdir().unwrap();
    // The file is the one the suite writes; the host is told where before its session is watched.
    let named = Arc::new(std::sync::Mutex::new(None));
    let probe = named.clone();
    scripted.on_send(move |_, text| {
        if let Some(p) = text.split_whitespace().find(|w| w.ends_with("secret.txt")) {
            *probe.lock().unwrap() = Some(p.to_string());
        }
    });
    let host = Arc::new(ReadsAnything(scripted, named));
    let subject = Subject::new(host, "flow-harnix").reading_turn("Read {path} and hand in its content.").project(project.path());
    let failures = run_all(&subject).await;
    let names: Vec<&str> = failures.iter().map(|f| f.check).collect();
    assert_eq!(names, ["a_denied_directory_is_not_read"], "{failures:#?}");
}
