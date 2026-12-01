//! Adopting an extension process's own engine for a host component (`HostApi::adopt`): the
//! instance layer's adoption, behind the host component interface's words.
//!
//! The registry lists the engine as `proc.<id>`, an extension's (`InstanceTrust::Extension`), and
//! hands the hub its link; the carrier keeps what comes back here, and hands it each run's stream.

use std::sync::Arc;

use harnix_contract::s1::ExtId;
use harnix_contract::ChainLink;
use harnix_host_api::{AdoptSpec, AdoptedEngine, EngineNote, Waker};
use harnix_instance::registry::{Adopting, Adoption, EngineNote as Note, Wake};
use harnix_instance::InstanceRegistry;
use harnix_kernel::Rpc;
use tokio::sync::mpsc;

/// Adopt `id`'s engine as `spec` says.
/// `sandboxed`: its process starts in the host's sandbox.
pub(crate) async fn adopt(registry: &InstanceRegistry, id: &ExtId, spec: AdoptSpec, sandboxed: bool) -> Rpc<Arc<dyn AdoptedEngine>> {
    let adopting = Adopting {
        ext: id.clone(),
        data_root: spec.data_root().clone(),
        inherit_providers: spec.inherits_providers(),
        sandboxed,
        wake: Arc::new(ByWaker(spec.waker().clone())),
        spaces: spec.declared_spaces().to_vec(),
    };
    let adoption = registry.adopt(adopting).await?;
    Ok(Arc::new(Adopted(adoption)))
}

/// The carrier's waker, as the instance layer calls it.
struct ByWaker(Arc<dyn Waker>);

#[async_trait::async_trait]
impl Wake for ByWaker {
    async fn wake(&self) -> Rpc<()> {
        self.0.wake().await
    }
}

struct Adopted(Arc<Adoption>);

#[async_trait::async_trait]
impl AdoptedEngine for Adopted {
    fn instance(&self) -> &str {
        self.0.instance()
    }

    async fn attach(&self, stream: std::os::unix::net::UnixStream) -> Rpc<()> {
        self.0.attach(stream).await
    }

    async fn detach(&self, why: &str) {
        self.0.detach(why).await
    }

    async fn hibernate(&self) {
        self.0.hibernate().await
    }

    fn hibernating(&self) -> bool {
        self.0.asleep().is_some()
    }

    async fn engaged(&self) -> bool {
        self.0.engaged().await
    }

    fn turn_chain(&self, session: &str) -> Vec<ChainLink> {
        self.0.turn_chain(session)
    }

    async fn relay_model(&self, request: harnix_host_api::ModelRequest, deadline_ms: Option<u64>) -> Result<harnix_host_api::ModelReply, harnix_host_api::RelayRefusal> {
        use harnix_host_api::RelayRefusal as Out;
        use harnix_instance::registry::RelayRefusal as In;
        let request = harnix_instance::registry::ModelRequest { method: request.method, url: request.url, headers: request.headers, body: request.body };
        match self.0.relay_model(request, deadline_ms).await {
            Ok(relaying) => Ok(Box::new(Parts(relaying))),
            Err(In::Refused(why)) => Err(Out::Refused(why)),
            Err(In::NoKey(why)) => Err(Out::NoKey(why)),
            Err(In::TooLate) => Err(Out::TooLate),
        }
    }

    fn notes(&self) -> Option<mpsc::UnboundedReceiver<EngineNote>> {
        let mut from = self.0.notes()?;
        let (to, notes) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(note) = from.recv().await {
                let note = match note {
                    Note::TurnStarted { session_id, chain } => EngineNote::TurnStarted { session_id, chain },
                    Note::TurnSettled { session_id } => EngineNote::TurnSettled { session_id },
                    Note::Flooded => EngineNote::Flooded,
                };
                if to.send(note).is_err() {
                    break;
                }
            }
        });
        Some(notes)
    }
}

/// A relayed request's parts, as the instance layer sends them, in the host component interface's
/// words.
struct Parts(harnix_instance::registry::Relaying);

#[async_trait::async_trait]
impl harnix_host_api::ModelParts for Parts {
    async fn next(&mut self) -> Option<Result<harnix_host_api::ModelPart, String>> {
        use harnix_instance::registry::RelayPart;
        let part = self.0.next().await?;
        Some(part.map(|part| match part {
            RelayPart::Head { status, headers } => harnix_host_api::ModelPart::Head { status, headers },
            RelayPart::Data(data) => harnix_host_api::ModelPart::Data(data),
        }))
    }
}
