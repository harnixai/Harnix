//! `harnix.ui`: what the page draws for whom — each extension's interface entry (what it declared,
//! and whether it is enabled), and the interface modules and frames the extensions publish. A method, and a topic of the same value pushed when
//! any of it changes: the shell activates a UI package for an extension that comes up, and takes
//! back everything one that went down registered, without a reload.
//!
//! The assembly's to answer: it is the one layer that knows every extension and every source of
//! modules. The value itself is the host's ([`harnix_host::UiModules`]).

use std::sync::Arc;

use harnix_kernel::{Rpc, TopicSource};
use serde_json::Value;

pub(crate) use harnix_host::{UiModules, UI};

/// `harnix.ui` as a topic: computed afresh whenever the modules say it changed.
pub(crate) struct UiTopic(pub Arc<UiModules>);

#[async_trait::async_trait]
impl TopicSource for UiTopic {
    async fn compute(&self, _params: &Value) -> Rpc<Value> {
        Ok(self.0.view())
    }
}
