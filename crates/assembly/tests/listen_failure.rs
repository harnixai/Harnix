//! A listener that cannot bind (the port is taken) is an error the process returns, and the
//! extensions that had started are stopped first.

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};

use harnix_assembly::App;
use harnix_ext::{Extension, ExtensionContext, Manifest, Registrar};

static STARTED: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);

struct Watched;

#[async_trait::async_trait]
impl Extension for Watched {
    type Config = ();

    fn manifest(&self) -> Manifest {
        Manifest::new("watched", "0.0.1")
    }

    fn register(&self, _r: &mut Registrar<'_, ()>) {}

    async fn start(&self, _cx: ExtensionContext) -> anyhow::Result<()> {
        STARTED.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn stop(&self) {
        STOPPED.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_listener_that_cannot_bind_still_stops_the_extensions() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("HARNIX_STATE_DIR", dir.path().join("state"));
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let args: Vec<OsString> = ["product", "--port", &port, "--host", "127.0.0.1"].iter().map(OsString::from).collect();
    let result = App::builder().name("listen-failure", "0.0.1").extension(Watched).ungranted().args(args).run();
    assert!(result.is_err(), "a taken port is an error");
    assert!(STARTED.load(Ordering::SeqCst), "the extension had started");
    assert!(STOPPED.load(Ordering::SeqCst), "the extension was not stopped");
}
