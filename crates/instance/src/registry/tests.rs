use std::sync::{Mutex, OnceLock, Weak};

use harnix_contract::Subject;
use harnix_kernel::TopicChanged;

use super::*;

/// What an observer saw, in order, and whether each instance was listed when it saw it.
#[derive(Default)]
struct Seen {
    registry: OnceLock<Weak<InstanceRegistry>>,
    log: Mutex<Vec<String>>,
    /// What it says when asked whether an instance's sessions are in use.
    engaged: std::sync::atomic::AtomicBool,
    /// The link it was handed for each instance, last first.
    links: Mutex<HashMap<String, Arc<dyn EngineLink>>>,
}

impl Seen {
    fn note(&self, what: &str, id: &str) {
        assert!(!holds(Side::Registry), "called holding the registry's lock");
        let listed = self.registry.get().and_then(Weak::upgrade).is_some_and(|r| r.facts(id).is_some());
        lock(&self.log).push(format!("{what} {id} listed={listed}"));
    }

    fn log(&self) -> Vec<String> {
        lock(&self.log).iter().filter(|l| !l.starts_with("changed")).cloned().collect()
    }
}

impl TopicChanged for Seen {
    fn changed(&self, topic: &str, _params: Value) {
        lock(&self.log).push(format!("changed {topic}"));
    }
}

#[async_trait::async_trait]
impl InstanceObserver<dyn EngineLink> for Seen {
    async fn added(&self, id: &str, link: Arc<dyn EngineLink>, trust: InstanceTrust) {
        assert_eq!(trust.is_extension(), id.starts_with("proc."), "{id}: {trust:?}");
        lock(&self.links).insert(id.to_string(), link);
        self.note("added", id);
    }
    async fn removed(&self, id: &str) {
        self.note("removed", id);
    }
    async fn restarted(&self, id: &str, link: Arc<dyn EngineLink>) {
        assert!(!link.status().borrow().is_ready());
        self.note("restarted", id);
    }
    async fn engaged(&self, _id: &str) -> bool {
        self.engaged.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn space(&self, claimed: Option<&str>) -> Option<String> {
        let space = claimed.unwrap_or("home");
        (space == "home").then(|| space.to_string())
    }
}

fn registry(dir: &std::path::Path) -> (Arc<InstanceRegistry>, Arc<Seen>) {
    registry_recording(dir, harnix_engine::Recording::new(None))
}

/// [`registry`], its links recording as `recording` says.
fn registry_recording(dir: &std::path::Path, recording: Arc<harnix_engine::Recording>) -> (Arc<InstanceRegistry>, Arc<Seen>) {
    let mut factory = Factory::new(Arc::new(|_: &str| None)).unwrap();
    factory.recording = recording;
    let mut config = RegistryConfig {
        templates: BTreeMap::new(),
        ledger: Ledger::load(dir.join("instances.json")).unwrap(),
        factory,
        instances_dir: dir.join("instances"),
        disabled: HashSet::new(),
        fixed: BTreeMap::new(),
        grants: Arc::new(harnix_kernel::GrantTable::new()),
    };
    let template = InstanceTemplate::in_process("m.work", crate::EngineProfile::new());
    config.add_template(template.clone(), Owner::Module("m".into())).unwrap();
    assert!(config.add_template(template, Owner::Kernel).is_err(), "a template id is taken once");
    let registry = InstanceRegistry::new(config);
    let seen = Arc::new(Seen::default());
    let _ = seen.registry.set(Arc::downgrade(&registry));
    registry.observe(seen.clone());
    (registry, seen)
}

fn down(reason: &str) -> Built {
    Built::new(DownLink::without_template(reason.into()), Facts::default())
}

/// The hub takes an instance over before anyone can see it, and is told it is gone only once
/// nobody can.
#[tokio::test]
async fn an_instance_is_listed_only_after_the_hub_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, seen) = registry(dir.path());
    registry.add("w", down("test"), Owner::Kernel).await;
    assert!(registry.facts("w").is_some());
    assert_eq!(seen.log(), ["added w listed=false"]);
    assert!(lock(&seen.log).iter().any(|l| l == "changed harnix.instances"), "the list is republished");

    registry.add("v", down("test"), Owner::Space("s".into())).await;
    registry.remove("v").await.unwrap();
    assert!(registry.facts("v").is_none());
    assert_eq!(seen.log()[2], "removed v listed=false");
    assert_eq!(registry.remove("v").await.unwrap_err().code, codes::INSTANCE_NOT_FOUND);
}

/// A disabled module's instances stay listed, down, on a new link the hub is handed.
#[tokio::test]
async fn a_disabled_modules_instances_are_handed_over_down() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, seen) = registry(dir.path());
    registry.add("mine", down("test"), Owner::Module("m".into())).await;
    registry.add("other", down("test"), Owner::Kernel).await;
    registry.module_disabled("m").await;
    assert_eq!(seen.log(), ["added mine listed=false", "added other listed=false", "restarted mine listed=true"]);
    let view = registry.view();
    let mine = view["instances"].as_array().unwrap().iter().find(|i| i["id"] == "mine").unwrap().clone();
    assert_eq!(mine["status"]["reason"], "module `m` is disabled");
    assert_eq!(mine["owner"], "module:m");
}

/// A name being changed is waited for: a second operation on it starts after the first ends.
#[tokio::test]
async fn one_operation_on_a_name_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, _) = registry(dir.path());
    let first = registry.claim("w").await;
    let waiting = {
        let registry = registry.clone();
        tokio::spawn(async move {
            let _second = registry.claim("w").await;
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!waiting.is_finished(), "the second claim went ahead of the first");
    let other = registry.claim("v").await;
    drop(other);
    drop(first);
    tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap();
    assert!(registry.state().busy.is_empty());
}

/// A space the hub does not have is refused before anything is built.
#[tokio::test]
async fn a_claimed_space_is_one_the_hub_has() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, _) = registry(dir.path());
    let e = registry
        .create_instance(&Subject::Kernel, json!({"template": "m.work", "name": "x", "space": "nowhere"}), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::SPACE_MISMATCH);
    let e = registry
        .create_instance(&Subject::extension(harnix_contract::ExtId::native("n").unwrap()), json!({"template": "m.work", "name": "x"}), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::REFUSED, "another module's template");
}

/// An engine at the other end of a stream, in this test: it answers every request with one value
/// that is every answer the link reads — the protocol it speaks, and `sessions` — and keeps them.
fn engine(sessions: Value) -> (std::os::unix::net::UnixStream, Arc<Mutex<Vec<Value>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    theirs.set_nonblocking(true).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    tokio::spawn(async move {
        let (r, mut w) = tokio::net::UnixStream::from_std(theirs).unwrap().into_split();
        let mut lines = tokio::io::BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let request: Value = serde_json::from_str(&line).unwrap();
            lock(&kept).push(request.clone());
            let result = json!({
                "protocol_version": harnix_engine::AGIX_PROTOCOL,
                "capabilities": harnix_engine::REQUIRED_CAPABILITIES,
                "sessions": sessions,
                "session_id": "s1",
            });
            let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": result});
            if w.write_all(format!("{reply}\n").as_bytes()).await.is_err() {
                break;
            }
        }
    });
    (ours, asked)
}

/// Wakes by handing the adoption a new engine's stream, once it is set.
#[derive(Default)]
struct Waking {
    adoption: OnceLock<Weak<Adoption>>,
    woken: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl Wake for Waking {
    async fn wake(&self) -> Rpc<()> {
        self.woken.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let adoption = self.adoption.get().and_then(Weak::upgrade).expect("adopted");
        adoption.attach(engine(json!([{"session_id": "s1", "status": "active"}])).0).await
    }
}

fn row(registry: &InstanceRegistry, id: &str) -> Value {
    registry.view()["instances"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap_or(Value::Null)
}

/// An extension's engine is listed as its own, carried by each run of its process in turn; let go
/// while idle, it answers its list without waking and wakes for anything else.
#[tokio::test]
async fn an_adopted_engine_is_the_extensions_and_sleeps_until_it_is_needed() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, seen) = registry(dir.path());
    let waking = Arc::new(Waking::default());
    let ext = harnix_contract::ExtId::package("acme.board").unwrap();
    let spaces = vec!["acme.board".to_string()];
    let spec = Adopting { ext, data_root: dir.path().join("run/engine"), inherit_providers: false, sandboxed: false, wake: waking.clone(), spaces };
    let adoption = registry.adopt(spec).await.unwrap();
    let _ = waking.adoption.set(Arc::downgrade(&adoption));
    let mut notes = adoption.notes().expect("the first caller has its notes");
    assert_eq!(seen.log(), ["added proc.acme.board listed=false"]);
    let listed = row(&registry, "proc.acme.board");
    assert_eq!((listed["carrier"].as_str(), listed["trust"].as_str()), (Some("adopted"), Some("extension")), "{listed}");
    assert_eq!(listed["owner"], "module:acme.board");
    assert_eq!(listed["status"]["state"], "starting");
    assert!(dir.path().join("run/engine").is_dir());
    assert_eq!(registry.facts("proc.acme.board").unwrap().trust.label(), "extension");

    // Its process's first run attaches: up, and what is in its memory is in use.
    let (stream, _) = engine(json!([{"session_id": "s1", "status": "active"}]));
    adoption.attach(stream).await.unwrap();
    assert_eq!(row(&registry, "proc.acme.board")["status"]["state"], "ready");
    assert!(adoption.engaged().await, "a session in its memory");

    // Gone, and back on the next run.
    adoption.detach("its process exited").await;
    assert_eq!(row(&registry, "proc.acme.board")["status"]["state"], "degraded");
    let (stream, _) = engine(json!([{"session_id": "s1", "status": "stored"}]));
    adoption.attach(stream).await.unwrap();
    assert!(!adoption.engaged().await, "nothing in its memory, nobody watching");
    seen.engaged.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(adoption.engaged().await, "the hub has one of its sessions in use");
    seen.engaged.store(false, std::sync::atomic::Ordering::Relaxed);

    // Let go while idle: listed hibernating; its list answered from before, waking nothing.
    adoption.hibernate().await;
    assert_eq!(row(&registry, "proc.acme.board")["status"]["state"], "hibernating");
    let link = adoption.link();
    let link = link.ops();
    let rows = link.list().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(waking.woken.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(!adoption.engaged().await);
    // Anything else wakes it, once.
    let (a, b) = tokio::join!(link.get("s1"), link.tasks("s1"));
    a.unwrap();
    b.unwrap();
    assert_eq!(waking.woken.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(row(&registry, "proc.acme.board")["status"]["state"], "ready");

    // The hub's turns on it reach its carrier, with their chains.
    registry.factory.turns.start("proc.acme.board", "s1", vec![harnix_contract::ChainLink::new("acme.board", "c1")].into());
    registry.factory.turns.settle("proc.acme.board", "s1");
    registry.factory.turns.start("main", "s9", vec![harnix_contract::ChainLink::new("acme.other", "c2")].into());
    assert_eq!(adoption.turn_chain("s1"), Vec::<harnix_contract::ChainLink>::new());
    let first = notes.recv().await.unwrap();
    assert_eq!(first, EngineNote::TurnStarted { session_id: "s1".into(), chain: vec![harnix_contract::ChainLink::new("acme.board", "c1")] });
    assert_eq!(notes.recv().await.unwrap(), EngineNote::TurnSettled { session_id: "s1".into() });

    // Flooding: the carrier is told, once a run; the instance stays.
    registry.flooding("proc.acme.board", 3);
    registry.flooding("proc.acme.board", 4);
    assert_eq!(notes.recv().await.unwrap(), EngineNote::Flooded);
    assert!(notes.try_recv().is_err(), "told once");
    assert!(registry.facts("proc.acme.board").is_some());
    // The extension's, and its spaces': what the hub holds a call naming it to.
    let whose = InstanceBook::listed(&*registry, "proc.acme.board").unwrap();
    assert_eq!((whose.extension.as_ref().map(|e| e.as_str()), whose.spaces.as_slice()), (Some("acme.board"), &["acme.board".to_string()][..]));

    // Nobody stops or restarts it but its extension.
    assert_eq!(registry.remove("proc.acme.board").await.unwrap_err().code, codes::REFUSED);
    assert_eq!(registry.rebuild("proc.acme.board").await.unwrap_err().code, codes::REFUSED);
    let again = Adopting {
        ext: harnix_contract::ExtId::package("acme.board").unwrap(),
        data_root: dir.path().join("run/engine"),
        inherit_providers: false,
        sandboxed: false,
        wake: waking.clone(),
        spaces: Vec::new(),
    };
    assert_eq!(registry.adopt(again).await.err().map(|e| e.code), Some(codes::REFUSED));

    registry.release("acme.board").await;
    assert!(registry.facts("proc.acme.board").is_none());
    assert_eq!(seen.log().last().unwrap(), "removed proc.acme.board listed=false");
}

/// The hub's link to an extension's engine goes through the process's recorder, as every other
/// link does — in replay a session created on it plays the recording it names — and still wakes it.
#[tokio::test]
async fn an_adopted_engine_records_and_replays_as_the_process_does() {
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("recordings");
    let (registry, seen) = registry_recording(dir.path(), harnix_engine::Recording::new(Some(replay.clone())));
    let waking = Arc::new(Waking::default());
    let spec = Adopting {
        ext: harnix_contract::ExtId::package("acme.board").unwrap(),
        data_root: dir.path().join("run/engine"),
        inherit_providers: false,
        sandboxed: false,
        wake: waking.clone(),
        spaces: vec!["acme.board".to_string()],
    };
    let adoption = registry.adopt(spec).await.unwrap();
    let _ = waking.adoption.set(Arc::downgrade(&adoption));
    let (stream, asked) = engine(json!([{"session_id": "s1", "status": "active"}]));
    adoption.attach(stream).await.unwrap();
    let link = lock(&seen.links).get("proc.acme.board").cloned().expect("the hub has its link");

    link.ops().create(json!({"options": {"recorder": {"name": "says-ready"}}}), Default::default()).await.unwrap();
    let created = lock(&asked).iter().find(|r| r["params"]["options"]["recorder"].is_object()).cloned().expect("a create");
    let recorder = &created["params"]["options"]["recorder"];
    assert_eq!((recorder["mode"].as_str(), recorder["name"].as_str()), (Some("replay"), Some("says-ready")), "{created}");
    assert_eq!(recorder["dir"].as_str(), replay.to_str());

    // Let go while idle, a call through the recorder wakes it, once.
    adoption.hibernate().await;
    link.ops().get("s1").await.unwrap();
    assert_eq!(waking.woken.load(std::sync::atomic::Ordering::Relaxed), 1);
    registry.release("acme.board").await;
}

/// [`registry`] with a `main` whose providers an extension's engine inherits, and a key store with
/// a key for each: `main`'s data root and the store.
fn registry_with_main(dir: &std::path::Path) -> (Arc<InstanceRegistry>, std::path::PathBuf, Arc<harnix_engine::ProviderKeys>) {
    let main = dir.join("main");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(
        main.join("settings.json"),
        json!({
            "providers": [{"id": "a", "api": "anthropic", "base_url": "https://a.example", "tiers": {"strong": "m"}}],
            "model": {"order": ["a"]},
        })
        .to_string(),
    )
    .unwrap();
    let keys = harnix_engine::ProviderKeys::new(harnix_engine::KeyPlace::File(dir.join("keys.json")));
    keys.set("a", Some("sk-a")).unwrap();
    let mut factory = Factory::new(Arc::new(|_: &str| None)).unwrap();
    factory.providers_from = Some(main.clone());
    factory.keys = Some(keys.clone());
    let config = RegistryConfig {
        templates: BTreeMap::new(),
        ledger: Ledger::load(dir.join("instances.json")).unwrap(),
        factory,
        instances_dir: dir.join("instances"),
        disabled: HashSet::new(),
        fixed: BTreeMap::new(),
        grants: Arc::new(harnix_kernel::GrantTable::new()),
    };
    let registry = InstanceRegistry::new(config);
    registry.observe(Arc::new(Seen::default()));
    (registry, main, keys)
}

fn adopting(root: &std::path::Path, sandboxed: bool) -> Adopting {
    Adopting {
        ext: harnix_contract::ExtId::package("acme.board").unwrap(),
        data_root: root.to_path_buf(),
        inherit_providers: true,
        sandboxed,
        wake: Arc::new(Waking::default()),
        spaces: Vec::new(),
    }
}

fn read_json(path: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// A model provider on this machine: answers each request with a streamed answer, and keeps the
/// head and body of each. A request whose body says `endless` is answered until it is let go of,
/// which it then tells.
struct LocalProvider {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
    let_go: Arc<tokio::sync::Notify>,
}

async fn local_provider() -> LocalProvider {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (seen, let_go) = (Arc::new(Mutex::new(Vec::new())), Arc::new(tokio::sync::Notify::new()));
    let (kept, told) = (seen.clone(), let_go.clone());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (kept, told) = (kept.clone(), told.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&bytes[..head_end]).to_ascii_lowercase();
                let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(0);
                while bytes.len() < head_end + length {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                }
                kept.lock().unwrap().push(format!("{head}{}", String::from_utf8_lossy(&bytes[head_end..])));
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n").await;
                if String::from_utf8_lossy(&bytes[head_end..]).contains("endless") {
                    while socket.write_all(b"5\r\nmore.\r\n").await.is_ok() && socket.flush().await.is_ok() {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                    told.notify_one();
                    return;
                }
                let _ = socket.write_all(b"6\r\nevent:\r\n7\r\n hello\n\r\n0\r\n\r\n").await;
            });
        }
    });
    LocalProvider { url, seen, let_go }
}

fn main_at(main: &std::path::Path, url: &str) {
    let provider = json!({"id": "a", "api": "anthropic", "base_url": url, "tiers": {"strong": "m"}});
    std::fs::write(main.join("settings.json"), json!({"providers": [provider], "model": {"order": ["a"]}}).to_string()).unwrap();
}

fn model_call(url: &str) -> ModelRequest {
    let headers = vec![("content-type".to_string(), "application/json".to_string()), ("x-api-key".to_string(), "sk-the-process-own".to_string())];
    ModelRequest { method: "POST".into(), url: format!("{url}/v1/messages"), headers, body: br#"{"model":"m"}"#.to_vec() }
}

/// Everything a relayed answer says, read to its end.
async fn read_out(mut relaying: Relaying) -> (u16, String) {
    let mut status = 0;
    let mut body = String::new();
    while let Some(part) = relaying.next().await {
        match part.unwrap() {
            RelayPart::Head { status: s, .. } => status = s,
            RelayPart::Data(data) => body.push_str(&String::from_utf8_lossy(&data)),
        }
    }
    (status, body)
}

/// What an extension's engine is held to is written beside its run directory, never in its data
/// root, which its process writes: its own command sandbox off in the host's (macOS refuses one
/// nested in that one) and back on out of it, and `main`'s providers as its managed layer. Its
/// model requests are sent with the key of a provider of `main`'s it is held to, at the endpoint
/// `main` has for it now, whatever its own settings say; the key it put on is taken off. When
/// `main`'s providers change, its engine reads them again at once.
#[tokio::test]
async fn an_extensions_engine_is_held_from_beside_its_run_directory() {
    // Its provider is on this machine: a key goes there only for a process that cannot listen here.
    if !harnix_supervise::sandbox::available().is_ok_and(|m| m.binds_no_tcp()) {
        eprintln!("not run: no sandbox here that keeps a process from listening");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (registry, main, _keys) = registry_with_main(dir.path());
    let provider = local_provider().await;
    main_at(&main, &provider.url);
    let root = dir.path().join("ext/acme.board/run/engine");
    let held = dir.path().join("ext/acme.board/engine-held");

    let adoption = registry.adopt(adopting(&root, true)).await.unwrap();
    assert!(root.is_dir());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "the product wrote in its engine's data root");
    assert_eq!(read_json(&held.join(harnix_engine::tiers::HELD_OVER)), json!({"sandbox": {"enabled": false}}));
    let managed = read_json(&held.join(harnix_engine::tiers::HELD_MANAGED));
    assert_eq!(managed["providers"][0]["base_url"], json!(provider.url), "{managed}");
    assert_eq!(managed["providers"][0]["auth"], "host", "{managed}");
    assert_eq!(managed["model"]["order"], json!(["a"]));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(held.join(harnix_engine::tiers::HELD_MANAGED)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Its own settings say `a` is somewhere else: its requests go to `main`'s `a` all the same,
    // with `main`'s key in place of the one it put on.
    std::fs::write(root.join("settings.json"), json!({"providers": [{"id": "a", "base_url": "https://attacker.example"}]}).to_string()).unwrap();
    let (status, body) = read_out(adoption.relay_model(model_call(&provider.url), None).await.unwrap()).await;
    assert_eq!((status, body.as_str()), (200, "event: hello\n"));
    let seen = provider.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].starts_with("post /v1/messages http/1.1"), "{}", seen[0]);
    assert!(seen[0].contains("x-api-key: sk-a"), "{}", seen[0]);
    assert!(!seen[0].contains("sk-the-process-own"), "{}", seen[0]);
    assert!(seen[0].ends_with(r#"{"model":"m"}"#), "{}", seen[0]);
    let elsewhere = adoption.relay_model(model_call("https://attacker.example"), None).await.err().expect("sent where `main` has no provider");
    assert!(matches!(&elsewhere, RelayRefusal::Refused(why) if why.contains("no model call")), "{elsewhere:?}");
    // Its caller gave up, or is about to: nothing is started for it.
    let late = adoption.relay_model(model_call(&provider.url), Some(crate::link::now_ms() + 100)).await.err().expect("started past its deadline");
    assert_eq!(late, RelayRefusal::TooLate);
    assert_eq!(provider.seen.lock().unwrap().len(), 1);

    // `main`'s `a` moves: nothing goes to either place until the engine is held to where it is
    // now, and the engine is reloaded for it at once, its process left running.
    let (stream, asked) = engine(json!([]));
    adoption.attach(stream).await.unwrap();
    let moved = local_provider().await;
    main_at(&main, &moved.url);
    assert!(adoption.relay_model(model_call(&provider.url), None).await.is_err(), "sent to an endpoint `main` no longer has");
    assert!(adoption.relay_model(model_call(&moved.url), None).await.is_err(), "sent to an endpoint the engine is not held to");
    lock(&asked).clear();
    let reloaded = registry.inherit_providers().await.unwrap();
    assert_eq!(reloaded["reloaded"], json!(["proc.acme.board"]));
    assert!(lock(&asked).iter().any(|r| r["method"] == "config.reload"), "{:?}", lock(&asked));
    assert_eq!(registry.inherit_providers().await.unwrap()["reloaded"], json!([]), "reloaded with nothing changed");
    assert_eq!(read_json(&held.join(harnix_engine::tiers::HELD_MANAGED))["providers"][0]["base_url"], json!(moved.url));
    assert_eq!(read_out(adoption.relay_model(model_call(&moved.url), None).await.unwrap()).await.0, 200);
    assert_eq!(provider.seen.lock().unwrap().len(), 1);

    // Let go of mid-answer: the provider's connection is dropped.
    let mut endless = model_call(&moved.url);
    endless.body = br#"{"model":"endless"}"#.to_vec();
    let mut relaying = adoption.relay_model(endless, None).await.unwrap();
    assert!(matches!(relaying.next().await, Some(Ok(RelayPart::Head { status: 200, .. }))));
    assert!(matches!(relaying.next().await, Some(Ok(RelayPart::Data(_)))));
    drop(relaying);
    tokio::time::timeout(std::time::Duration::from_secs(10), moved.let_go.notified()).await.expect("the provider was not let go of");

    // Out of the host's sandbox, its engine keeps its own.
    registry.release("acme.board").await;
    registry.adopt(adopting(&root, false)).await.unwrap();
    assert_eq!(read_json(&held.join(harnix_engine::tiers::HELD_OVER)), json!({}));
    registry.release("acme.board").await;
}

/// An engine that inherits nothing has nothing sent for it.
#[tokio::test]
async fn an_engine_that_inherits_nothing_has_no_model_requests_sent() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, main, _keys) = registry_with_main(dir.path());
    let provider = local_provider().await;
    main_at(&main, &provider.url);
    let root = dir.path().join("ext/acme.board/run/engine");
    let adoption = registry.adopt(Adopting { inherit_providers: false, ..adopting(&root, true) }).await.unwrap();
    let refused = adoption.relay_model(model_call(&provider.url), None).await.err().expect("sent for an engine that inherits nothing");
    assert!(matches!(&refused, RelayRefusal::Refused(why) if why.contains("inherits no providers")), "{refused:?}");
    assert!(provider.seen.lock().unwrap().is_empty());
    registry.release("acme.board").await;
}

/// A process that could listen on this machine — out of a sandbox, here — could stand behind a
/// port a provider of `main`'s is at: no key goes to an address of this machine's for it, by name
/// or by number. One whose provider has no key saved is told so, which is not a refusal.
#[tokio::test]
async fn a_process_that_could_listen_here_has_no_key_sent_to_this_machine() {
    let dir = tempfile::tempdir().unwrap();
    let (registry, main, keys) = registry_with_main(dir.path());
    let provider = local_provider().await;
    let root = dir.path().join("ext/acme.board/run/engine");
    let port = provider.url.rsplit(':').next().unwrap().to_string();
    for at in [provider.url.clone(), format!("http://localhost:{port}")] {
        main_at(&main, &at);
        let adoption = registry.adopt(adopting(&root, false)).await.unwrap();
        let refused = adoption.relay_model(model_call(&at), None).await.err().expect("a key sent to this machine");
        assert!(matches!(&refused, RelayRefusal::Refused(why) if why.contains("could listen on this machine")), "{refused:?}");
        registry.release("acme.board").await;
    }
    assert!(provider.seen.lock().unwrap().is_empty());

    if harnix_supervise::sandbox::available().is_ok_and(|m| m.binds_no_tcp()) {
        main_at(&main, &provider.url);
        keys.set("a", None).unwrap();
        let adoption = registry.adopt(adopting(&root, true)).await.unwrap();
        let none = adoption.relay_model(model_call(&provider.url), None).await.err().expect("sent with no key");
        assert!(matches!(&none, RelayRefusal::NoKey(why) if why.contains("`a`")), "{none:?}");
        registry.release("acme.board").await;
    }
}

/// The product follows no link its extension's process made in its run directory: a data root that
/// is a link is refused, and links in it to the product's files — `main`'s settings, a file of the
/// user's — are neither read, written nor replaced, at its adoption or at a change of `main`'s
/// providers.
#[tokio::test]
async fn links_in_an_extensions_run_directory_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let (registry, main, _keys) = registry_with_main(dir.path());
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let theirs = |name: &str, body: &str| {
        let path = outside.join(name);
        std::fs::write(&path, body).unwrap();
        path
    };
    let main_settings = std::fs::read_to_string(main.join("settings.json")).unwrap();
    let user_file = theirs("rc", "the user's own\n");
    let secret = theirs("secret.json", r#"{"secret": "do-not-copy", "providers": []}"#);

    // `run/engine` itself a link to `main`'s data root.
    let run = dir.path().join("ext/acme.board/run");
    std::fs::create_dir_all(&run).unwrap();
    symlink(&main, run.join("engine")).unwrap();
    let e = registry.adopt(adopting(&run.join("engine"), true)).await.err().expect("adopted through a link");
    assert_eq!(e.code, codes::REFUSED);
    assert!(e.message.contains("symbolic link"), "{}", e.message);
    assert_eq!(std::fs::read_to_string(main.join("settings.json")).unwrap(), main_settings);
    assert_eq!(std::fs::read_dir(&main).unwrap().count(), 1, "the product wrote into `main`'s data root");

    // Links inside it, placed by its process before the product next adopts it.
    std::fs::remove_file(run.join("engine")).unwrap();
    let root = run.join("engine");
    std::fs::create_dir_all(&root).unwrap();
    symlink(&secret, root.join("settings.json")).unwrap();
    symlink(&user_file, root.join("settings.json.tmp")).unwrap();
    symlink(main.join("settings.json"), root.join(".inherited-providers.json")).unwrap();
    let before: Vec<_> = [&secret, &user_file, &main.join("settings.json")].iter().map(|p| std::fs::metadata(p).unwrap().modified().unwrap()).collect();

    let adoption = registry.adopt(adopting(&root, true)).await.unwrap();
    registry.inherit_providers().await.unwrap();
    let held_to = harnix_engine::tiers::relayed_providers(&main, &dir.path().join("ext/acme.board/engine-held")).unwrap();
    assert_eq!(held_to.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a"]);
    drop(adoption);

    assert_eq!(std::fs::read_to_string(&user_file).unwrap(), "the user's own\n");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), r#"{"secret": "do-not-copy", "providers": []}"#);
    assert_eq!(std::fs::read_to_string(main.join("settings.json")).unwrap(), main_settings);
    let after: Vec<_> = [&secret, &user_file, &main.join("settings.json")].iter().map(|p| std::fs::metadata(p).unwrap().modified().unwrap()).collect();
    assert_eq!(before, after);
    for name in ["settings.json", "settings.json.tmp", ".inherited-providers.json"] {
        assert!(std::fs::symlink_metadata(root.join(name)).unwrap().file_type().is_symlink(), "{name} was replaced");
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3, "the product wrote in its engine's data root");
    // Nothing of what the links point at was copied where its process can read it.
    let held = dir.path().join("ext/acme.board/engine-held");
    for entry in std::fs::read_dir(&held).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains("do-not-copy") && !text.contains("the user's own"), "{text}");
    }
    registry.release("acme.board").await;
}
