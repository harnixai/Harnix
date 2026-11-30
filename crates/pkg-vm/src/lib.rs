//! The WebAssembly runtime for Harnix packages.
//!
//! A package's backend logic and its agent tools are WebAssembly
//! components (the `harnix:ext` world in `wit/ext.wit`). This crate is the
//! whole of the boundary between them and Harnix: it owns the one wasmtime
//! engine a process has, loads the precompiled artifacts the store ships, and
//! runs each package in its own [`PackageVm`].
//!
//! # One VM per package
//!
//! An [`PackageVm`] is a boundary, not a process. It holds the package's
//! component, linked once; a **resident** backend instance — one long-lived
//! store with the package's state, its subscriptions and its timers,
//! entered by one call at a time; and a fresh, short-lived instance for every
//! tool call and event, so tool calls run concurrently and a bad one damages
//! nothing that outlives it. Memory is accounted per package across all of
//! them, calls are bounded by a deadline, and what keeps faulting — a tool, or
//! a backend that crashes again after its rebuild — is set aside rather than
//! retried forever.
//!
//! # What the host provides
//!
//! The crate depends on nothing else of Harnix's. What a component may ask of
//! the host — call a hub method, publish a topic, subscribe, reach the
//! network, store a value — goes through traits the host implements
//! ([`VmHost`], [`HttpFetcher`], [`KvStore`]), and every one of those
//! requests is checked against the package's declared [`Capabilities`]
//! here, before the host sees it. wasmtime's own types do not appear in the
//! public API, so nothing outside this crate names wasmtime.
//!
//! # Precompiled only
//!
//! The product build links no compiler: it deserializes artifacts the store
//! compiled for its [`WasmEngine::fingerprint`]. The `compile` feature adds
//! Cranelift for development, tests and the store's own build tool
//! (`harnix-wasm-compile`). Every artifact is compiled for the target's
//! baseline [`CPU`], so one compiled on one machine loads on every machine
//! of its target triple.

mod bindings;
mod engine;
mod fs;
mod health;
mod host;
mod kv;
mod services;
mod spec;
mod state;
mod storage;
mod sync;
mod vm;

pub use bindings::WIT_PACKAGE;
pub use engine::{PackageComponent, WasmEngine, CPU, EPOCH_TICK, WASMTIME_VERSION};
pub use health::{HealthSnapshot, VmState, FAULT_LIMIT};
pub use kv::{FileKv, KvError, KvStore, MemoryKv, MAX_KEY_BYTES};
pub use services::{
    FunctionCall, VmHost, HttpFetcher, HttpRequest, HttpResponse, NoNetwork, ProgressSink, Services,
};
pub use spec::{PackageDirs, PackageSpec, Capabilities, FsGrant, Limits};
/// How the files a quota counts are measured: for a host that reports what a package keeps
/// while it is not running.
pub use storage::dir_bytes;
pub use vm::{
    PackageError, PackageVm, CallFailure, HookDecision, ToolDef, ToolOutput, WeakPackageVm, World,
    HEALTHY_PERIOD, MAX_SUBSCRIPTIONS, MAX_TIMERS,
};
