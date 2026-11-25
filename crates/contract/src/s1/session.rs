//! A session's name, and the call chain a turn runs on behalf of.

/// A session's full name: the instance it is on and its id there. An identity key: it gets no
/// other field.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct SessionRef {
    pub instance: String,
    pub session_id: String,
}

impl SessionRef {
    pub fn new(instance: impl Into<String>, session_id: impl Into<String>) -> Self {
        Self { instance: instance.into(), session_id: session_id.into() }
    }
}

/// One turn of a session: the instance, the session and the turn's id there — the id the host
/// gave the turn when it started it, which the engine's recordings and telemetry name it by too.
/// What a call made on behalf of the turn carries, to say which turn it was for. An identity key.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct TurnRef {
    pub instance: String,
    pub session_id: String,
    pub turn_id: String,
}

impl TurnRef {
    pub fn new(instance: impl Into<String>, session_id: impl Into<String>, turn_id: impl Into<String>) -> Self {
        Self { instance: instance.into(), session_id: session_id.into(), turn_id: turn_id.into() }
    }

    /// The session the turn is of.
    pub fn session(&self) -> SessionRef {
        SessionRef::new(self.instance.as_str(), self.session_id.as_str())
    }
}

/// One link of a call chain: the extension that made a call, and that call's id. A tool call made
/// on behalf of a session carries the chain that led to the session's turn.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChainLink {
    ext: String,
    call: String,
}

impl ChainLink {
    pub fn new(ext: impl Into<String>, call: impl Into<String>) -> Self {
        Self { ext: ext.into(), call: call.into() }
    }

    pub fn ext(&self) -> &str {
        &self.ext
    }

    pub fn call(&self) -> &str {
        &self.call
    }
}
