//! `WasmTools`: the running packages' tools in every session of an instance this process builds
//! or spawns, over this process's one host. What a tool or a hook is, is `harnix_carrier_shared::provider`'s.
//!
//! A tool provider (`harnix_ext::engine::ToolProvider`) the component gives every engine this
//! process builds or spawns (`engine_everywhere`). Its tools are offered on the instance's link to
//! the engine — sub-agents, team members and background tasks have them too — and offered again
//! each time a package starts or stops: a package enabled now is in the next session built, and one
//! disabled now is not (a session already built keeps what it was built with until it is rebuilt).
//!
//! A call runs in an instance of its own (`Control::call_tool`), with the calling session's
//! project as its read-only `/project` when the manifest asks for `${project}`. Its `events` hook
//! always runs: the host is in this process, so there is no process to wake or wait for.

use std::sync::Arc;

use harnix_carrier_shared::{ControlSource, PackageTools, Roster};
use harnix_pkg_port::Control;

use crate::kernel::CarrierKernel;
use crate::registry::Registry;

pub use harnix_carrier_shared::tools::{MAX_NOTE, NAME};

/// The running packages' tools and hooks, for an instance's sessions.
pub type WasmTools = PackageTools<InProcess>;

/// This process's one host, for every package.
pub struct InProcess {
    registry: Arc<Registry>,
    kernel: Arc<CarrierKernel>,
}

impl InProcess {
    pub(crate) fn new(registry: Arc<Registry>, kernel: Arc<CarrierKernel>) -> Self {
        Self { registry, kernel }
    }
}

#[async_trait::async_trait]
impl ControlSource for InProcess {
    fn roster(&self) -> &Roster {
        &self.registry
    }

    async fn for_call(&self, _: &str) -> Option<Arc<dyn Control>> {
        self.registry.control()
    }

    async fn for_hook(&self, _: &str) -> Result<Option<Arc<dyn Control>>, String> {
        Ok(self.registry.control())
    }

    fn gives_project(&self) -> bool {
        true
    }

    /// Opening the session claiming the space: the engine answers a session of another space
    /// with `SPACE_MISMATCH`.
    async fn in_spaces(&self, spaces: &[(String, String)], session: &str) -> bool {
        let Ok(cx) = self.kernel.cx() else { return false };
        for (space, instance) in spaces {
            if cx.sessions().in_space(space).open(instance, session).await.is_ok() {
                return true;
            }
        }
        false
    }
}
