//! The showcase's component: a `backend-ext` (`harnix:ext`, `crates/pkg-vm/wit/ext.wit`) — a
//! resident backend, and the agent's tools, each tool call in an instance of its own.
//!
//! # The backend
//!
//! One instance for the whole process, started with the application (`init`) and stopped with it
//! (`stop`). Its methods are `example.showcase.<name>`, declared in `harnix-ext.toml`:
//!
//! | method | shows |
//! |---|---|
//! | `notes.add {text}` | params checked against the manifest's schema; the key-value store; the `notes` topic |
//! | `notes.list`, `notes.clear` | the same store, read and emptied |
//! | `counter.bump` | state in the instance's own memory, which a recycled instance loses |
//! | `state` | what the backend knows: what its tools ask it for, with `host.call` |
//! | `timer.start {ms, times?}` | `host.set-timer`: each firing publishes `heartbeat` |
//! | `fetch {url}` | slow work started, then reported: a job at once; a timer makes the request (`host.http-request`, to a host in `net` only) and publishes it on `fetched` |
//! | `session.start {message, space, …}` | driving the agent: `harnix.session.create` and `harnix.session.send` in its own space, as `ext:example.showcase` |
//! | `overreach` | a call its `calls` does not list: refused, and on the record |
//! | `recall {later?}` | a call back into its own backend while it answers: refused at once (`reentrant`); `later`, the same from a timer, told by `state` (`recalled`) |
//! | `spin`, `crash` | what a timeout and a trap do to the instance |
//! | `card.post {session_id, space, …}` | an entry in the flow of a session of its own space (`harnix.session.entries.append`), which the shell draws as the manifest's card |
//! | `agent.describe {text, session_id?}` | `host.call-function`: a function of its own agent package (`describe`, in `agent/plugin.toml`), run by the agent engine — in the session's environment when one is given |
//! | `complete {trigger, name, query}` | the candidates of its `/showcase` command and its `@notes` source |
//! | `sessions.group {space, sessions}` | how its space's left column groups sessions: those it put a card in, and the rest |
//!
//! It subscribes to `harnix.sessions.status` in `init` (listed in its `calls` as
//! `topic:harnix.sessions.status`) and counts what arrives at `on-topic`.
//!
//! # The tools
//!
//! | tool | shows |
//! |---|---|
//! | `echo {text}` | a plain answer, with structured content beside it |
//! | `count {key?}` | the application's key-value storage, which outlives the call's instance |
//! | `config` | `host.config()`: the manifest's `[config]`, with the profile's settings over it |
//! | `read_project {path}` | the calling session's project, read-only, at `/project` |
//! | `slow {steps?, ms?}` | progress while it runs (`host.progress`), and being cancelled |
//! | `vetoed` | nothing: the event hook below refuses every call to it |
//! | `crash` | a trap: three in a row set the tool aside, and the backend and the other tools go on |
//! | `board` | the backend's state, asked of it with `host.call` — a tool cannot see its memory |
//!
//! The `events` export (the `backend-ext-events` world) sees the calls of the showcase's own tools
//! — the manifest's `[events]` says no more — and refuses the one its configuration names
//! (`blocked_tool`). It is also told when a turn settles in one of its own spaces' sessions
//! (`[events] on`): it logs it, and keeps the last one for `state` (`last_turn_settled`).

wit_bindgen::generate!({
    path: "../../../../crates/pkg-vm/wit",
    world: "backend-ext-events",
});

use exports::harnix::ext::backend::{ExtError, Guest as Backend};
use exports::harnix::ext::events::{Guest as Events, HookDecision};
use exports::harnix::ext::tools::{Guest as Tools, ToolDef, ToolOutput};
use harnix::ext::host;
use serde_json::{json, Value};
use std::sync::Mutex;

struct Showcase;

const ID: &str = "example.showcase";
/// Where the last settled turn is kept: events run in instances of their own, which keep nothing.
const LAST_TURN: &str = "last_turn_settled";
/// Where the notes are kept: the key-value store, so they outlive a recycled instance.
const NOTES: &str = "notes";
/// The sessions it put a card in, for `sessions.group`.
const CARDS: &str = "cards";

/// The backend's memory: gone when the instance is replaced, which is the point of `counter`.
#[derive(Default)]
struct Memory {
    pending_review: Value,
    flow_request: Value,
    previous: Value,
    notification: Value,
    inboxes: std::collections::BTreeMap<String, Inbox>,
    counter: u64,
    ticks: u64,
    /// Firings left of the timer `timer.start` armed.
    ticks_left: u64,
    tick_ms: u64,
    /// Values seen on `harnix.sessions.status`, and how many sessions the last one had running.
    status_seen: u64,
    running_sessions: u64,
    started_ms: u64,
    /// The last `fetch` job started, and the URL of each one still to run, by job.
    fetch_job: u64,
    fetching: Vec<(u64, String)>,
    /// How the call back into itself a `recall {later}` timer made went.
    recalled: Value,
}

struct Inbox {
    grant: String,
    handle: String,
    subscription: String,
    events: Vec<Value>,
}

fn space_events(method: &str, params: &Value) -> Result<Value, ExtError> {
    let space = match params["space"].as_str() {
        Some(space @ (ID | "example.showcase.chats")) => space,
        _ => return Err(error(5, "unknown showcase space")),
    };
    let invoke = |input: Value| -> Result<Value, ExtError> {
        let result = host::call("packages.sidecar", &input.to_string()).map_err(|e| error(5, e))?;
        serde_json::from_str(&result).map_err(|e| error(5, format!("{e}")))
    };
    match method {
        "native.watch" => {
            let grant = params["grant"].as_str().ok_or_else(|| error(5, "missing grant"))?;
            let grants = invoke(json!({"action":"list"}))?;
            let rows = grants.as_array().ok_or_else(|| error(5, "invalid grant list"))?;
            let g = rows.iter().find(|g| g["grant"] == grant).ok_or_else(|| error(5, "unknown grant"))?;
            // An app may be reauthorized while its VM stays resident.
            if memory(|m| m.inboxes.get(space).is_some_and(|i| {
                rows.iter().any(|row| row["grant"] == i.grant && row["handle"] == i.handle)
            })) {
                return Err(error(5, "already watching"));
            }
            let handle = match g["handle"].as_str() {
                Some(h) => h.to_owned(),
                None => invoke(json!({"action":"open","grant":grant}))?["handle"].as_str()
                    .ok_or_else(|| error(5, "missing handle"))?.to_owned(),
            };
            let subscribed = invoke(json!({"action":"subscribe","event":"changed","grant":grant,"handle":handle}))?;
            let subscription = subscribed["subscription"].as_str().ok_or_else(|| error(5, "missing subscription"))?;
            let reply = json!({"handle":handle,"subscription":subscription});
            memory(|m| m.inboxes.insert(space.to_owned(), Inbox {
                grant: grant.to_owned(), handle, subscription: subscription.to_owned(), events: Vec::new(),
            }));
            Ok(reply)
        }
        "native.unwatch" => {
            let input = memory(|m| m.inboxes.get(space).map(|i| json!({
                "action":"unsubscribe","grant":i.grant,"handle":i.handle,"subscription":i.subscription,
            }))).ok_or_else(|| error(5, "not watching"))?;
            memory(|m| m.inboxes.remove(space));
            invoke(input)
        }
        _ => Ok(memory(|m| m.inboxes.get(space).map_or_else(|| json!([]), |i| json!(i.events)))),
    }
}

static MEMORY: Mutex<Option<Memory>> = Mutex::new(None);

fn memory<T>(f: impl FnOnce(&mut Memory) -> T) -> T {
    let mut guard = MEMORY.lock().unwrap();
    f(guard.get_or_insert_with(Memory::default))
}

fn error(code: i32, message: impl Into<String>) -> ExtError {
    ExtError {
        code,
        message: message.into(),
        data_json: None,
    }
}

fn config() -> Value {
    serde_json::from_str(&host::config()).unwrap_or(Value::Null)
}

/// What the store holds under `key`: nothing there reads as nothing, and so does storage that
/// would not read — logged, since the next write over it is the one that would lose it.
fn stored(key: &str) -> Option<Vec<u8>> {
    host::kv_get(key).unwrap_or_else(|e| {
        host::log("error", &format!("reading `{key}`: {e}"));
        None
    })
}

fn notes() -> Vec<Value> {
    stored(NOTES)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keep the notes and tell whoever watches the `notes` topic.
fn save(notes: &[Value]) -> Result<(), ExtError> {
    let bytes = serde_json::to_vec(notes).unwrap_or_default();
    host::kv_set(NOTES, &bytes).map_err(|e| error(2, e))?;
    let _ = host::publish("notes", &json!({"notes": notes, "count": notes.len()}).to_string());
    Ok(())
}

fn carded() -> Vec<String> {
    stored(CARDS)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// `{en, zh-CN}`: the shell shows the reader's.
fn words(en: &str, zh: &str) -> Value {
    json!({"en": en, "zh-CN": zh})
}

/// The `/showcase…` commands and the `@notes` source. A command names the method the shell runs for
/// it — one of the showcase's own, nothing else; a note is put in the composer.
fn complete(params: &Value) -> Value {
    let query = params["query"].as_str().unwrap_or_default().to_lowercase();
    let candidates: Vec<Value> = match (params["trigger"].as_str(), params["name"].as_str()) {
        (Some("/"), Some("showcase")) => vec![
            json!({
                "replacement": "/showcase-bump",
                "description": words("Count one more on the showcase's counter", "在示例应用的计数器上再数一个"),
                "call": {"method": "counter.bump"},
                "done": words("Counted one more", "又数了一个"),
            }),
            json!({
                "replacement": "/showcase-clear",
                "description": words("Take every note off the showcase's board", "撤下示例应用留言板上的所有留言"),
                "call": {"method": "notes.clear"},
                "done": words("The board is empty", "留言板空了"),
            }),
        ],
        (Some("@"), Some("notes")) => notes()
            .iter()
            .filter_map(|n| n["text"].as_str())
            .filter(|text| query.is_empty() || text.to_lowercase().contains(&query))
            .take(10)
            .map(|text| {
                json!({
                    "replacement": format!("“{text}” "),
                    "label": format!("notes:{text}"),
                    "description": words("A note on the showcase's board", "示例应用留言板上的留言"),
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    json!({"candidates": candidates})
}

fn state() -> Value {
    let (counter, ticks, status_seen, running, started) = memory(|m| {
        (m.counter, m.ticks, m.status_seen, m.running_sessions, m.started_ms)
    });
    json!({
        "notes": notes().len(),
        "counter": counter,
        "ticks": ticks,
        "status_seen": status_seen,
        "running_sessions": running,
        "started_ms": started,
        "recalled": memory(|m| m.recalled.clone()),
        "last_turn_settled": stored(LAST_TURN).and_then(|b| serde_json::from_slice::<Value>(&b).ok()),
        "secret_set": host::secret("SHOWCASE_TOKEN").is_some(),
        // How long it is, so a test can tell the profile's from anything else of that name.
        "secret_length": host::secret("SHOWCASE_TOKEN").map_or(0, |s| s.len()),
    })
}

impl Backend for Showcase {
    fn init(config: String) -> Result<(), String> {
        let config: Value = serde_json::from_str(&config).unwrap_or(Value::Null);
        memory(|m| {
            *m = Memory::default();
            m.started_ms = host::now_ms();
        });
        // Every change to which sessions are running arrives at `on-topic`. Not being let watch is
        // no reason not to start: the board works without it.
        if config["watch_sessions"].as_bool().unwrap_or(true) {
            if let Err(e) = host::subscribe("harnix.sessions.status", "{}") {
                host::log("warn", &format!("not watching the sessions: {e}"));
            }
        }
        host::log("info", "the showcase's backend started");
        Ok(())
    }

    fn handle(method: String, params: String, caller: String) -> Result<String, ExtError> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        let answer = match method.as_str() {
            // Opt-in fixture methods. Only packages declaring these methods can call them.
            "native.watch" | "native.unwatch" | "native.events" => space_events(&method, &params)?,
            "checks.last" => memory(|m| m.flow_request.clone()),
            "checks.spec" | "steps.build" | "checks.worker" => {
                memory(|m| m.flow_request = params.clone());
                let context = &params["context"];
                let subject = &context["subject"];
                let mut reply = json!({"execution":params["execution"],"digest":params["digest"],"state":"done"});
                if params["phase"] == "cancel" {
                    reply["state"] = json!("cancelled");
                } else if method == "steps.build" {
                    reply["result"] = json!({"revision":context["inputs"]["revision"]});
                } else if subject == "wait" || params["phase"] == "start" {
                    reply["state"] = json!("pending");
                } else if subject == "replay" || (subject == "SR" && memory(|m| !m.previous.is_null())) {
                    reply = memory(|m| m.previous.clone());
                } else if subject != "missing" {
                    let mut slices = if subject == "invalid" { 0 } else { 1 };
                    if method == "checks.worker" {
                        let grant = &params["binding"]["grant"];
                        let native = |args: Value| -> Result<Value, ExtError> {
                            let raw = host::call("packages.sidecar", &args.to_string()).map_err(|e| error(5, e))?;
                            serde_json::from_str(&raw).map_err(|e| error(5, e.to_string()))
                        };
                        let handle = native(json!({"action":"open","grant":grant}))?;
                        let work = native(json!({"action":"invoke","grant":grant,"handle":handle["handle"],"method":"work"}))?;
                        slices = work["result"].as_i64().ok_or_else(|| error(5, "worker failed"))?;
                    }
                    reply["result"] = json!({"verdict":if slices>0 {"pass"} else {"fail"},
                        "summary":"specification checked","facts":{"slices":slices},
                        "evidence":[{"path":"spec.json","size":2,"sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"}]});
                    memory(|m| m.previous = reply.clone());
                }
                reply
            }
            "review.queue" => {
                memory(|m| m.pending_review = params.clone());
                host::set_timer("review", 150).map_err(|e| error(3, e))?;
                json!({"queued":true})
            }
            "review.update" => {
                let name = match params["action"].as_str() {
                    Some("upsert") => "packages.inbox.upsert",
                    Some("resolve") => "packages.inbox.resolve",
                    Some("withdraw") => "packages.inbox.withdraw",
                    Some("list") => "packages.inbox.list",
                    _ => return Err(error(5, "unknown review action")),
                };
                let raw = host::call(name, &params["item"].to_string()).map_err(|e| error(5, e))?;
                serde_json::from_str(&raw).map_err(|e| error(5, e.to_string()))?
            }
            "native.event" => memory(|m| m.notification.clone()),
            "native.call" | "workflow.call" => {
                let target = if method == "native.call" {
                    "packages.sidecar"
                } else {
                    match params["target"].as_str() {
                        Some(name @ ("flow.start" | "flow.list" | "flow.get" | "flow.cancel" | "flow.confirm")) => name,
                        _ => return Err(error(5, "unknown flow operation")),
                    }
                };
                let result = host::call(target, &params["input"].to_string()).map_err(|e| error(5, e))?;
                serde_json::from_str(&result).map_err(|e| error(5, format!("{e}")))?
            }
            "notes.add" => {
                let caller: Value = serde_json::from_str(&caller).unwrap_or(Value::Null);
                let mut all = notes();
                all.push(json!({
                    "text": params["text"],
                    "by": caller["subject"],
                    "at_ms": host::now_ms(),
                }));
                save(&all)?;
                json!({"count": all.len()})
            }
            "notes.list" => json!({"notes": notes()}),
            "notes.clear" => {
                save(&[])?;
                json!({"count": 0})
            }
            "counter.bump" => json!({"counter": memory(|m| { m.counter += 1; m.counter })}),
            // An inbound HTTP request, when the manifest declares a `[[route]]`: answered with
            // what the backend was told of it, so a test sees the method, the path and the caller.
            route if route.starts_with("route:") => {
                let caller: Value = serde_json::from_str(&caller).unwrap_or(Value::Null);
                json!({
                    "status": 200,
                    "headers": [["content-type", "application/json"]],
                    "body": json!({
                        "route": &route["route:".len()..],
                        "method": params["method"],
                        "path": params["path"],
                        "query": params["query"],
                        "body_bytes": params["body_b64"].as_str().map_or(0, str::len),
                        "caller": caller["subject"],
                    }).to_string(),
                })
            }
            "state" => state(),
            "timer.start" => {
                let ms = params["ms"].as_u64().unwrap_or(500);
                let times = params["times"].as_u64().unwrap_or(1).clamp(1, 100);
                memory(|m| {
                    m.ticks_left = times;
                    m.tick_ms = ms;
                });
                host::set_timer("tick", ms).map_err(|e| error(3, e))?;
                json!({"armed": true, "ms": ms, "times": times})
            }
            "fetch" => {
                // A request takes as long as the host does. Made here, the caller would wait that
                // long, and a call past `timeout_ms` recycles the backend. So the method starts the
                // job and answers; a timer makes the request and publishes what came of it on
                // `fetched`. (The timer holds the backend while it runs, as a call would: work longer
                // than one request is split over several firings.)
                let url = params["url"].as_str().unwrap_or_default().to_string();
                let job = memory(|m| {
                    m.fetch_job += 1;
                    m.fetching.push((m.fetch_job, url.clone()));
                    m.fetch_job
                });
                host::set_timer(&format!("fetch:{job}"), 0).map_err(|e| error(3, e))?;
                json!({"job": job, "url": url, "started": true})
            }
            "session.start" => {
                // The agent, driven by the application: a session of its own, and a prompt.
                let mut create = json!({"instance": "main"});
                for key in ["project_root", "options", "space"] {
                    if !params[key].is_null() {
                        create[key] = params[key].clone();
                    }
                }
                let created = host::call("harnix.session.create", &create.to_string()).map_err(|e| error(5, e))?;
                let created: Value = serde_json::from_str(&created).unwrap_or(Value::Null);
                let session_id = created["session_id"].clone();
                // A session of the application's own space, claimed: a package reaches no other.
                let send = json!({
                    "instance": "main",
                    "session_id": session_id,
                    "space": params["space"],
                    "message": params["message"].as_str().unwrap_or("Hello from the showcase's backend"),
                });
                let sent = host::call("harnix.session.send", &send.to_string()).map_err(|e| error(5, e))?;
                json!({
                    "instance": "main",
                    "session_id": session_id,
                    "sent": serde_json::from_str::<Value>(&sent).unwrap_or(Value::Null),
                })
            }
            "overreach" => {
                // Its `calls` do not list this; the answer is the refusal, as the backend got it.
                match host::call("packages.uninstall", &json!({"id": ID}).to_string()) {
                    Ok(answer) => json!({"refused": false, "answer": answer}),
                    Err(refusal) => json!({"refused": true, "message": refusal}),
                }
            }
            "recall" if params["later"].as_bool() == Some(true) => {
                // The same from a timer, which no call of the product's waits on: refused at once
                // all the same, the backend held on the firing it answers.
                host::set_timer("recall", 0).map_err(|e| error(3, e))?;
                json!({"armed": true})
            }
            "recall" => {
                // Back into its own backend, which is busy answering this very call: the product
                // works out the chain from the call this one was made for, and the backend is
                // refused at once (`reentrant`) instead of waiting for itself until the timeout.
                match host::call(&format!("{ID}.state"), "{}") {
                    Ok(answer) => json!({"refused": false, "answer": serde_json::from_str::<Value>(&answer).unwrap_or(Value::Null)}),
                    Err(refusal) => json!({"refused": true, "message": refusal}),
                }
            }
            "spin" => loop {
                std::hint::black_box(memory(|m| m.counter));
            },
            "crash" => panic!("the showcase was asked to crash"),
            "card.post" => {
                // An entry in the session's log, for people: the shell draws its `card` event as the
                // manifest's `[[inline.flow_block]]`, with this payload in its placeholders.
                let caller: Value = serde_json::from_str(&caller).unwrap_or(Value::Null);
                let session_id = params["session_id"].as_str().unwrap_or_default().to_string();
                let instance = params["instance"].as_str().unwrap_or("main");
                let entry = json!({
                    "instance": instance,
                    "session_id": session_id,
                    "space": params["space"],
                    "event": "card",
                    "payload": {
                        "title": params["title"].as_str().unwrap_or("A card from the showcase"),
                        "body": params["body"].as_str().unwrap_or("The board has **notes**, a counter and a heartbeat."),
                        "notes": notes().len(),
                        "by": caller["subject"],
                    },
                });
                let appended = host::call("harnix.session.entries.append", &entry.to_string()).map_err(|e| error(6, e))?;
                let mut cards = carded();
                if !cards.contains(&session_id) {
                    cards.push(session_id.clone());
                    let bytes = serde_json::to_vec(&cards).unwrap_or_default();
                    host::kv_set(CARDS, &bytes).map_err(|e| error(2, e))?;
                }
                json!({
                    "session_id": session_id,
                    "appended": serde_json::from_str::<Value>(&appended).unwrap_or(Value::Null),
                })
            }
            "agent.describe" => {
                // A function of its own agent package, by its name inside it: the host adds the
                // plugin's. A session, when given, must be one of the application's own spaces'.
                let session = params["session_id"].as_str();
                let input = json!({"text": params["text"]}).to_string();
                let answered = host::call_function("describe", &input, session, false, Some(3000))
                    .map_err(|e| error(4, e))?;
                serde_json::from_str::<Value>(&answered).unwrap_or(Value::Null)
            }
            "complete" => complete(&params),
            "sessions.group" => {
                // The shell hands over the space's sessions; the rest of them land in its `other`.
                let cards = carded();
                let ids: Vec<Value> = params["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["session_id"].as_str())
                    .filter(|id| cards.iter().any(|c| c == id))
                    .map(|id| json!(id))
                    .collect();
                json!({"groups": [{
                    "key": "cards",
                    "title": words("With a card", "有卡片的"),
                    "sessions": ids,
                }]})
            }
            other => return Err(error(-32601, format!("the showcase has no method `{other}`"))),
        };
        Ok(answer.to_string())
    }

    fn on_topic(topic: String, value: String) {
        if topic == "$sidecar" {
            let event: Value = serde_json::from_str(&value).unwrap_or(Value::Null);
            if event["event"] == "changed" && event["params"]["marker"] == 42 {
                let item = json!({"id":"signal","revision":1,"title":"Inspect signal","space":ID,"location":{"marker":42}});
                if let Err(why) = host::call("packages.inbox.upsert", &item.to_string()) {
                    host::log("error", &why);
                }
            }
            memory(|m| {
                for inbox in m.inboxes.values_mut() {
                    if event["handle"] == inbox.handle && event["grant"] == inbox.grant && event["subscription"] == inbox.subscription {
                        if inbox.events.len() == 32 { inbox.events.remove(0); }
                        inbox.events.push(event.clone());
                    }
                }
                m.notification = event;
            });
            return;
        }
        if topic != "harnix.sessions.status" {
            return;
        }
        let value: Value = serde_json::from_str(&value).unwrap_or(Value::Null);
        let running = value["sessions"].as_array().map_or(0, |s| s.len() as u64);
        memory(|m| {
            m.status_seen += 1;
            m.running_sessions = running;
        });
    }

    fn on_timer(id: String) {
        if id == "review" {
            let item = memory(|m| m.pending_review.take());
            if let Err(why) = host::call("packages.inbox.upsert", &item.to_string()) {
                host::log("error", &why);
            }
            return;
        }
        if id == "recall" {
            let began = host::now_ms();
            let outcome = host::call(&format!("{ID}.state"), "{}");
            let took_ms = host::now_ms().saturating_sub(began);
            memory(|m| {
                m.recalled = match outcome {
                    Ok(_) => json!({"refused": false, "took_ms": took_ms}),
                    Err(refusal) => json!({"refused": true, "message": refusal, "took_ms": took_ms}),
                }
            });
            return;
        }
        if let Some(job) = id.strip_prefix("fetch:").and_then(|j| j.parse::<u64>().ok()) {
            fetched(job);
            return;
        }
        if id != "tick" {
            return;
        }
        let (ticks, left, ms) = memory(|m| {
            m.ticks += 1;
            m.ticks_left = m.ticks_left.saturating_sub(1);
            (m.ticks, m.ticks_left, m.tick_ms)
        });
        let _ = host::publish(
            "heartbeat",
            &json!({"ticks": ticks, "at_ms": host::now_ms()}).to_string(),
        );
        if left > 0 {
            let _ = host::set_timer("tick", ms);
        }
    }

    fn stop() {
        host::log("info", "the showcase's backend stopped");
    }
}

/// Run the `fetch` job `job` and publish what came of it: the response, or the host's refusal.
fn fetched(job: u64) {
    let Some(url) = memory(|m| {
        let at = m.fetching.iter().position(|(j, _)| *j == job)?;
        Some(m.fetching.remove(at).1)
    }) else {
        return;
    };
    let value = match host::http_request("GET", &url, &[], None) {
        Ok(response) => json!({
            "job": job,
            "url": url,
            "status": response.status,
            "body": String::from_utf8_lossy(&response.body),
        }),
        Err(e) => json!({"job": job, "url": url, "error": e}),
    };
    let _ = host::publish("fetched", &value.to_string());
}

fn tool(name: &str, description: &str, schema: Value, read_only: bool) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        doc: None,
        input_schema: schema.to_string(),
        read_only,
        concurrency_safe: read_only,
    }
}

fn answer(content: impl Into<String>, structured: Option<Value>) -> ToolOutput {
    ToolOutput {
        content: content.into(),
        structured: structured.map(|v| v.to_string()),
        is_error: false,
    }
}

fn failure(content: impl Into<String>) -> ToolOutput {
    ToolOutput {
        content: content.into(),
        structured: None,
        is_error: true,
    }
}

impl Tools for Showcase {
    fn list_tools() -> Vec<ToolDef> {
        let object = |props: Value, required: &[&str]| json!({"type": "object", "properties": props, "required": required});
        let mut echo = tool(
            "echo",
            "Say `text` back, exactly",
            object(
                json!({"text": {"type": "string", "description": "What to say back"}}),
                &["text"],
            ),
            true,
        );
        echo.doc = Some(
            "Answers with the text it was given, and the same text as structured content.".into(),
        );
        vec![
            echo,
            tool(
                "count",
                "Count one more for `key` (default `visits`) and say the total",
                object(json!({"key": {"type": "string"}}), &[]),
                false,
            ),
            tool("config", "Show the showcase's configuration", object(json!({}), &[]), true),
            tool(
                "read_project",
                "Read a file of the current project, by its path relative to the project",
                object(json!({"path": {"type": "string"}}), &["path"]),
                true,
            ),
            tool(
                "slow",
                "Work for a while, reporting each step: `steps` (default 5) of `ms` (default 400) each",
                object(json!({"steps": {"type": "integer"}, "ms": {"type": "integer"}}), &[]),
                true,
            ),
            tool("vetoed", "A tool the showcase's own event hook refuses", object(json!({}), &[]), true),
            tool("crash", "Trap, every time: three in a row set this tool aside, and nothing else", object(json!({}), &[]), true),
            tool(
                "board",
                "What the showcase's backend holds now: its notes, its counter, its timer",
                object(json!({}), &[]),
                true,
            ),
        ]
    }

    fn call_tool(name: String, input: String, call_id: String) -> ToolOutput {
        let input: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
        match name.as_str() {
            "echo" => {
                let text = input["text"].as_str().unwrap_or_default().to_string();
                answer(text.clone(), Some(json!({"echoed": text})))
            }
            "count" => {
                let key = format!("count:{}", input["key"].as_str().unwrap_or("visits"));
                let n = match host::kv_get(&key) {
                    Ok(v) => v
                        .and_then(|v| String::from_utf8(v).ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0),
                    // Not "none yet": counting from 0 again would overwrite what is there.
                    Err(e) => return failure(format!("could not count: {e}")),
                } + 1;
                match host::kv_set(&key, n.to_string().as_bytes()) {
                    Ok(()) => answer(format!("count = {n}"), Some(json!({"count": n}))),
                    Err(e) => failure(format!("could not count: {e}")),
                }
            }
            "config" => {
                let config = config();
                answer(config.to_string(), Some(config))
            }
            "read_project" => {
                let path = input["path"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches('/');
                match std::fs::read_to_string(format!("/project/{path}")) {
                    Ok(text) => answer(text, None),
                    Err(e) => failure(format!("cannot read `{path}` in the project: {e}")),
                }
            }
            "slow" => {
                let steps = input["steps"].as_u64().unwrap_or(5).clamp(1, 100);
                let ms = input["ms"].as_u64().unwrap_or(400).min(10_000);
                for step in 1..=steps {
                    host::progress(&call_id, &format!("step {step} of {steps}"));
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                }
                answer(format!("worked through {steps} steps"), None)
            }
            "vetoed" => answer(
                "the event hook let this through, and it should not have",
                None,
            ),
            "crash" => panic!("the showcase's crash tool crashes"),
            // This instance is not the backend's: what the backend holds, it has to ask for.
            "board" => match host::call(&format!("{ID}.state"), "{}") {
                Ok(state) => {
                    let state: Value = serde_json::from_str(&state).unwrap_or(Value::Null);
                    answer(
                        format!(
                            "the board has {} notes; the counter is at {}",
                            state["notes"], state["counter"]
                        ),
                        Some(state),
                    )
                }
                Err(e) => failure(format!("the backend did not answer: {e}")),
            },
            other => failure(format!("the showcase has no tool `{other}`")),
        }
    }
}

impl Events for Showcase {
    fn on_event(event: String, payload: String) -> HookDecision {
        if event == "turn.settled" {
            // A notification: nothing it answers is read.
            host::log("info", &format!("a turn settled: {payload}"));
            if let Err(e) = host::kv_set(LAST_TURN, payload.as_bytes()) {
                host::log("warn", &format!("the last turn was not kept: {e}"));
            }
            return HookDecision::Proceed;
        }
        if event != "tool.before" {
            return HookDecision::Proceed;
        }
        let payload: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
        let blocked = config()["blocked_tool"].as_str().map(str::to_string);
        match (payload["tool"].as_str(), blocked) {
            (Some(tool), Some(blocked)) if tool == blocked => HookDecision::Block(format!(
                "`{tool}` is refused by the showcase's event hook (its `blocked_tool`)"
            )),
            _ => HookDecision::Proceed,
        }
    }
}

export!(Showcase);
