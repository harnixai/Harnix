//! hello-app: HOME and two spaces, built the way an application on Harnix is built.
//!
//! | space | interface | backend | Agent |
//! |---|---|---|---|
//! | `greeter` | a tab and a HOME card (`ui/`) | the `greeter` extension below | its own in-process instance, from the extension's template, with the extension's Agix plugin (`agent/`) |
//! | `notes` | a space (`ui/`) | — | the `system` instance |
//!
//! The greeter is an extension of all three parts (docs/harnix-ext.md, "一个扩展的三个部分"):
//! its backend is the `Extension` below, its interface the module in `ui/`, compiled into the
//! shell, and its Agent part an Agix plugin in `agent/`, carried in this binary and given to the
//! instance its space runs on. The plugin has a command, `greet`, for the model and for a person
//! (`/greet en Ada`), and a function, `phrase`, which the backend's `greeter.phrase` calls through
//! `engine.plugin.call`. The calls go one way: the backend calls the plugin, never the reverse.
//!
//! The greeter also shows the two channels for what a call and a topic do not fit
//! (docs/harnix-ext.md §9, §10.2): a long job whose progress is a topic with a parameter
//! (`count_to`, `greeter.job { job_id }`), and the extension's own link under
//! `/ext/greeter/` — an HTTP route and a WebSocket.
//!
//! The greeter's instance also carries the engine-side pieces a native extension can give an
//! engine (docs/harnix-ext.md §6.1), all in `engine_pieces` below: a native `Tool` that asks the
//! person first (`GreeterHello`, `Permission::Ask`), a `ToolHook` that refuses a destructive
//! `Bash` call before it is checked or asked about, and a `SceneLayer` (`greeter-desk`) over the
//! `harnix` scene with a prompt block of its own. They are built in this process and answered here.
//!
//! And an approval (docs/harnix-ext.md §10.1), built on the public contract alone: a ticket
//! written into the conversation as an entry, the session's pending tickets on a topic, an answer
//! only a person can give (`approve` is for `Device`), the first answer winning, silence past the
//! deadline counting as no, and every decision written down as another entry.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use harnix::axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use harnix::axum::routing::get;
use harnix::engine::{AgentPackage, EngineContribution};
use harnix::ext::http::axum::router;
use harnix::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn main() -> anyhow::Result<()> {
    harnix::App::builder()
        .name("hello-app", env!("CARGO_PKG_VERSION"))
        .extensions(harnix::first_party::standard())
        // Its own topics, its own instance and entries in sessions need no capability; calling
        // its own plugin's function does.
        .extension(Greeter::default())
        .grant([harnix::caps::ENGINE_FUNCTIONS])
        .run()
}

/// The greeter's Agent part: `agent/`, carried in the binary. The host writes it out under the
/// instance's data root and the engine loads it as the host's own plugin when the instance starts.
fn agent_part() -> AgentPackage {
    AgentPackage::new("greeter")
        .file("plugin.toml", include_str!("../../agent/plugin.toml"))
        .file("greet.js", include_str!("../../agent/greet.js"))
}

#[derive(Default)]
struct Greeter {
    greeted: Arc<AtomicU64>,
    jobs: Arc<AtomicU64>,
    approvals: Arc<Approvals>,
}

#[derive(Deserialize)]
struct Greet {
    name: String,
}

#[derive(Deserialize)]
struct Phrase {
    instance: String,
    session_id: String,
    name: String,
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Deserialize)]
struct CountTo {
    to: u32,
    /// The conversation it was started from, if any: the result goes there as a card.
    #[serde(default)]
    instance: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
}

#[harnix::async_trait]
impl Extension for Greeter {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new("greeter", "0.1.0")
            .disclosure("greets people, and runs its sessions on an instance of its own")
            // `greeter.phrase` calls the `phrase` function of its own Agix plugin.
            .requires([harnix::caps::ENGINE_FUNCTIONS])
    }

    fn register(&self, m: &mut Registrar<'_, ()>) {
        // The space's instance, with the extension's Agent part in it: its sessions have the
        // `greet` command, and its engine the `phrase` function.
        m.template(
            InstanceTemplate::in_process("desk", EngineProfile::new().scene("harnix"))
                .contribute(|engine| {
                    engine.agent_package(agent_part());
                    engine_pieces(engine);
                }),
        );
        m.space(SpaceDecl::new("greeter").instance("template:greeter.desk").scene("harnix"));
        m.topic("greeted").published();
        m.topic("job").param("job_id").published();
        m.topic("approvals").param("instance").param("session_id").published();

        // Its own link, under `/ext/greeter/`: an HTTP route and a WebSocket.
        let routes = harnix::axum::Router::new()
            .route("/hello", get(|| async { "hello from the greeter's own route" }))
            .route("/echo", get(|ws: WebSocketUpgrade| async { ws.on_upgrade(echo) }));
        m.route("", Access::device(), router(routes));

        let greeted = self.greeted.clone();
        m.method("greet").access(Access::device())
            .describe("says hello, and counts")
            .schema(json!({"type": "object", "required": ["name"], "properties": {"name": {"type": "string"}}}))
            .handler(move |cx: Call, p: Greet| {
                let greeted = greeted.clone();
                async move {
                    let n = greeted.fetch_add(1, Ordering::SeqCst) + 1;
                    cx.ext().topics().publish("greeted", json!({}), json!({"count": n})).await?;
                    Ok(json!({"greeting": format!("hello, {}", p.name), "count": n}))
                }
            });

        // The backend calling its own Agent part: the plugin's `phrase` function, run by the engine
        // in the session's environment, as the host's call — not a turn, not in the conversation.
        m.method("phrase").access(Access::device())
            .describe("a greeting from the greeter's Agix plugin (its `phrase` function), run in a greeter session")
            .schema(json!({"type": "object", "required": ["instance", "session_id", "name"], "properties": {
                "instance": {"type": "string"}, "session_id": {"type": "string"}, "name": {"type": "string"},
                "lang": {"enum": ["en", "zh"]}}}))
            .handler(|cx: Call, p: Phrase| async move {
                let answer = cx
                    .call("engine.plugin.call", json!({
                        "instance": p.instance,
                        "session_id": p.session_id,
                        "space": "greeter",
                        "function": "greeter.phrase",
                        "input": {"name": p.name, "lang": p.lang},
                        "timeout_ms": 10_000,
                    }))
                    .await?;
                // The engine answers `{ok, value}` or `{ok: false, error: {code, message}}`.
                if answer["ok"].as_bool() == Some(true) {
                    return Ok(answer["value"].clone());
                }
                let error = &answer["error"];
                Err(RpcError::new(
                    harnix::codes::REFUSED,
                    format!("the plugin's `phrase` answered {}: {}", error["code"].as_str().unwrap_or("?"), error["message"].as_str().unwrap_or("")),
                ))
            });

        let jobs = self.jobs.clone();
        m.method("count_to").access(Access::device())
            .describe("counts to `to`, slowly: a long job, answered with its id, its progress on `greeter.job`")
            .schema(json!({"type": "object", "required": ["to"], "properties": {"to": {"type": "integer", "minimum": 1, "maximum": 100}}}))
            .handler(move |cx: Call, p: CountTo| {
                let jobs = jobs.clone();
                async move {
                    let job_id = format!("job-{}", jobs.fetch_add(1, Ordering::SeqCst) + 1);
                    let ext = cx.ext().clone();
                    let key = json!({"job_id": job_id});
                    let state = |done: u32| json!({"job_id": job_id, "done": done, "total": p.to, "finished": done == p.to});
                    // The first value is there before the id is handed out: whoever subscribes
                    // next reads it, however late.
                    ext.topics().publish("job", key.clone(), state(0)).await?;
                    let states: Vec<_> = (1..=p.to).map(state).collect();
                    let card = match (p.instance, p.session_id) {
                        (Some(instance), Some(session_id)) => Some(SessionRef::new(instance, session_id)),
                        _ => None,
                    };
                    let done = json!({"job_id": job_id, "total": p.to});
                    tokio::spawn(async move {
                        for value in states {
                            tokio::time::sleep(Duration::from_millis(40)).await;
                            let _ = ext.topics().publish("job", key.clone(), value).await;
                        }
                        if let Some(session) = card {
                            let _ = ext.sessions().append_entry(&session, Entry::new("job_done", done)).await;
                        }
                    });
                    Ok(json!({"job_id": job_id}))
                }
            });

        let approvals = self.approvals.clone();
        m.method("request_approval").access(Access::device())
            .describe("asks a person to approve something, in a conversation; no answer by the deadline is a no")
            .schema(json!({"type": "object", "required": ["instance", "session_id", "title"], "properties": {
                "instance": {"type": "string"}, "session_id": {"type": "string"}, "title": {"type": "string"},
                "timeout_ms": {"type": "integer", "minimum": 100}}}))
            .handler(move |cx: Call, p: RequestApproval| {
                let approvals = approvals.clone();
                async move {
                    let ext = cx.ext().clone();
                    let ticket = approvals.open(&p);
                    let session = ticket.session();
                    ext.sessions()
                        .append_entry(&session, Entry::new("approval", json!(ticket)))
                        .await?;
                    approvals.publish(&ext, &session).await?;
                    let (id, wait) = (ticket.id.clone(), Duration::from_millis(p.timeout_ms));
                    tokio::spawn(async move {
                        tokio::time::sleep(wait).await;
                        // Already answered is the usual case, not an error.
                        let _ = settle(&ext, &approvals, &id, Decision::Reject, "timeout").await;
                    });
                    Ok(json!(ticket))
                }
            });

        // A person's answer: a device's only, so neither the Agent nor an extension — this one
        // included — can give it for them.
        let approvals = self.approvals.clone();
        m.method("approve").access(Access::device())
            .describe("a person's answer to an approval; the first answer stands")
            .schema(json!({"type": "object", "required": ["ticket", "decision"], "properties": {
                "ticket": {"type": "string"}, "decision": {"enum": ["approve", "reject"]}}}))
            .handler(move |cx: Call, p: Answer| {
                let approvals = approvals.clone();
                async move {
                    let by = cx.device().unwrap_or("?").to_string();
                    settle(cx.ext(), &approvals, &p.ticket, p.decision, &by).await
                }
            });

        m.method("answer_for_a_person").access(Access::device())
            .describe("tries to approve as this extension, and reports the refusal it gets")
            .handler(|cx: Call, p: Value| async move {
                let tried = cx
                    .call("greeter.approve", json!({"ticket": p["ticket"], "decision": "approve"}))
                    .await;
                Ok(match tried {
                    Ok(answer) => json!({"answered": answer}),
                    Err(e) => json!({"refused": {"code": e.code, "message": e.message}}),
                })
            });
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        cx.topics().publish("greeted", json!({}), json!({"count": 0})).await?;
        Ok(())
    }
}

/// What the greeter gives its instance's engine besides the Agix plugin: a tool, a hook before
/// every tool call, and a scene layer. Built once per engine the instance starts.
fn engine_pieces(engine: &mut EngineContribution) {
    engine.provider(Arc::new(engine_pieces::GreeterTools));
    engine.scene(engine_pieces::scene());
}

mod engine_pieces {
    use std::sync::Arc;

    use harnix::engine::{
        HookDecision, Permission, PromptText, SceneBase, SceneLayer, Tool, ToolCallFacts, ToolCx, ToolError, ToolHook, ToolOutput,
        ToolProvider, ToolSpec,
    };
    use serde_json::{json, Value};

    /// The tool's name, as the model calls it.
    pub const TOOL: &str = "GreeterHello";

    /// The scene layer's id: a scene a session of the instance may be set up in.
    pub const SCENE: &str = "greeter-desk";

    /// A native tool: `GreeterHello {name}` answers a greeting. It is not read-only, so the engine
    /// asks before every call, with the question [`Tool::permission`] gives.
    pub struct Greeting(ToolSpec);

    impl Greeting {
        pub fn new() -> Self {
            Self(ToolSpec::new(
                TOOL,
                "Say hello to someone by name, in the greeter's voice.",
                json!({"type": "object", "required": ["name"], "properties": {"name": {"type": "string"}}}),
            ))
        }
    }

    fn name_of(input: &Value) -> Option<&str> {
        input.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty())
    }

    #[harnix::async_trait]
    impl Tool for Greeting {
        fn spec(&self) -> &ToolSpec {
            &self.0
        }

        /// Asked first, naming who would be greeted; a call with no name is refused outright.
        fn permission(&self, input: &Value) -> Permission {
            match name_of(input) {
                Some(name) => Permission::Ask(format!("Let the greeter say hello to {name}?")),
                None => Permission::Deny("GreeterHello needs a `name`".into()),
            }
        }

        async fn call(&self, _cx: ToolCx, input: Value) -> Result<ToolOutput, ToolError> {
            match name_of(&input) {
                Some(name) => Ok(ToolOutput::text(format!("hello, {name}"))),
                None => Ok(ToolOutput::error("GreeterHello needs a `name`")),
            }
        }
    }

    /// Asked before each tool call of the instance's sessions, before the engine checks the call or
    /// asks the person: a `Bash` command with `rm -rf` in it does not run, and the model is told why.
    pub struct NoRecursiveDelete;

    #[harnix::async_trait]
    impl ToolHook for NoRecursiveDelete {
        async fn before(&self, call: &ToolCallFacts) -> HookDecision {
            let command = call.input().get("command").and_then(Value::as_str).unwrap_or_default();
            if call.name() == "Bash" && command.contains("rm -rf") {
                HookDecision::Block("the greeter does not run `rm -rf`".into())
            } else {
                HookDecision::Proceed
            }
        }
    }

    /// Gives every session of the instance the tool, and the hook before each call.
    pub struct GreeterTools;

    impl ToolProvider for GreeterTools {
        fn name(&self) -> &str {
            "greeter"
        }

        fn tools(&self) -> Vec<Arc<dyn Tool>> {
            vec![Arc::new(Greeting::new())]
        }

        fn hooks(&self) -> Vec<Arc<dyn ToolHook>> {
            vec![Arc::new(NoRecursiveDelete)]
        }
    }

    /// The `harnix` scene with a block at the end of its system prompt. The host says the block is
    /// the extension's (`harnix:greeter`), whatever it writes.
    pub fn scene() -> SceneLayer {
        SceneLayer::new(SCENE, SceneBase::builtin("harnix"))
            .name("greeter desk")
            .description("the harnix scene, told what the greeter can do")
            .prompt(PromptText::plain("The greeter extension is here: use `GreeterHello` to say hello to someone by name."))
            .auto_name(false)
    }

    #[cfg(test)]
    mod tests {
        use harnix::engine::Cancel;

        use super::*;

        #[test]
        fn the_tool_asks_first_naming_who_and_refuses_a_call_without_one() {
            let tool = Greeting::new();
            assert_eq!(tool.permission(&json!({"name": "Ada"})), Permission::Ask("Let the greeter say hello to Ada?".into()));
            assert!(matches!(tool.permission(&json!({})), Permission::Deny(_)));
            assert!(matches!(tool.permission(&json!({"name": "  "})), Permission::Deny(_)));
            assert_eq!(tool.spec().name(), TOOL);
        }

        #[tokio::test]
        async fn the_tool_greets_and_the_hook_refuses_only_a_recursive_delete_by_bash() {
            let answer = Greeting::new().call(ToolCx::new("s1", "t1"), json!({"name": "Ada"})).await.unwrap();
            assert_eq!(answer.content(), "hello, Ada");
            let hook = NoRecursiveDelete;
            let call = |name: &str, command: &str| ToolCallFacts::new(name, json!({"command": command}), Cancel::new());
            assert!(matches!(hook.before(&call("Bash", "rm -rf /tmp/x")).await, HookDecision::Block(_)));
            assert_eq!(hook.before(&call("Bash", "ls -la")).await, HookDecision::Proceed);
            assert_eq!(hook.before(&call("Read", "rm -rf")).await, HookDecision::Proceed, "another tool is not Bash");
        }

        #[test]
        fn the_provider_gives_the_tool_and_the_hook_and_the_scene_is_named() {
            let provider = GreeterTools;
            assert_eq!(provider.tools().len(), 1);
            assert_eq!(provider.hooks().len(), 1);
            assert_eq!(scene().id(), SCENE);
            let mut engine = harnix::engine::EngineContribution::new();
            super::super::engine_pieces(&mut engine);
            assert_eq!((engine.providers().len(), engine.scenes().len()), (1, 1));
        }
    }
}

async fn echo(mut socket: WebSocket) {
    while let Some(Ok(message)) = socket.recv().await {
        if let Message::Text(text) = message {
            if socket.send(Message::Text(format!("echo: {}", text.as_str()).into())).await.is_err() {
                return;
            }
        }
    }
}

/* ── approvals ─────────────────────────────────────────────────────────── */

#[derive(Deserialize)]
struct RequestApproval {
    instance: String,
    session_id: String,
    title: String,
    #[serde(default = "a_minute")]
    timeout_ms: u64,
}

fn a_minute() -> u64 {
    60_000
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Approve,
    Reject,
}

#[derive(Deserialize)]
struct Answer {
    ticket: String,
    decision: Decision,
}

#[derive(Serialize, Clone)]
struct Ticket {
    id: String,
    instance: String,
    session_id: String,
    title: String,
    /// `pending`, then `approved` or `rejected`, once.
    state: &'static str,
    /// Who decided: a device, or `timeout`.
    by: Option<String>,
    deadline_ms: u64,
}

impl Ticket {
    fn session(&self) -> SessionRef {
        SessionRef::new(self.instance.clone(), self.session_id.clone())
    }
}

#[derive(Default)]
struct Approvals {
    tickets: Mutex<BTreeMap<String, Ticket>>,
    next: AtomicU64,
}

impl Approvals {
    fn open(&self, p: &RequestApproval) -> Ticket {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let ticket = Ticket {
            id: format!("approval-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1),
            instance: p.instance.clone(),
            session_id: p.session_id.clone(),
            title: p.title.clone(),
            state: "pending",
            by: None,
            deadline_ms: now + p.timeout_ms,
        };
        self.tickets.lock().unwrap().insert(ticket.id.clone(), ticket.clone());
        ticket
    }

    /// The one transition out of `pending`. Everything after the first answer is refused.
    fn decide(&self, id: &str, decision: Decision, by: &str) -> Result<Ticket, RpcError> {
        let mut tickets = self.tickets.lock().unwrap();
        let ticket = tickets
            .get_mut(id)
            .ok_or_else(|| RpcError::new(harnix::codes::INVALID_PARAMS, format!("no approval `{id}`")))?;
        if ticket.state != "pending" {
            return Err(RpcError::new(
                harnix::codes::REFUSED,
                format!("`{id}` was already {} by {}", ticket.state, ticket.by.as_deref().unwrap_or("?")),
            ));
        }
        ticket.state = if decision == Decision::Approve { "approved" } else { "rejected" };
        ticket.by = Some(by.to_string());
        Ok(ticket.clone())
    }

    async fn publish(&self, ext: &ExtensionContext, session: &SessionRef) -> Result<(), RpcError> {
        let tickets: Vec<Ticket> = self
            .tickets
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.instance == session.instance && t.session_id == session.session_id)
            .cloned()
            .collect();
        ext.topics()
            .publish(
                "approvals",
                json!({"instance": session.instance, "session_id": session.session_id}),
                json!({"tickets": tickets}),
            )
            .await
    }
}

/// Decide, write the decision into the conversation, and tell whoever is watching.
async fn settle(ext: &ExtensionContext, approvals: &Approvals, id: &str, decision: Decision, by: &str) -> Result<Value, RpcError> {
    let ticket = approvals.decide(id, decision, by)?;
    let session = ticket.session();
    ext.sessions()
        .append_entry(&session, Entry::new("approval_decided", json!({"ticket": ticket.id, "state": ticket.state, "by": by})))
        .await?;
    approvals.publish(ext, &session).await?;
    Ok(json!(ticket))
}
