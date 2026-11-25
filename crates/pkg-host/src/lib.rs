//! Runs extension packages: the supervisor between a product and its packages' VMs.
//!
//! [`Host`] keeps what is running — one VM per package (`harnix-pkg-vm`), all on one engine —
//! and answers [`harnix_pkg_port::Control`]: putting a package's agent side in place,
//! starting and stopping it, its health and calls, its methods (checked against their schemas,
//! then queued for the resident backend), its tools (an instance per call, cancellable, with
//! progress), its event hook, and the values of what its backend subscribed to. An on-demand
//! backend hibernates while idle, and the next call starts it again (`idle.rs`). Everything it
//! needs from outside is two things: [`harnix_pkg_port::Kernel`] — registering the package's
//! names, what it does as itself (`host.call`, `publish`, `subscribe`), a tool call's progress —
//! and [`harnix_pkg_port::Agent`], the agent engine its tools and agent package go to.
//!
//! It reads packages with `harnix-pkg` and nothing else of the product: no kernel, no
//! hub, no agent engine, no HTTP framework. So the same host runs embedded in a product's process
//! (`harnix-carrier-inproc` lends it both over an extension's handle and context) or in a process of its
//! own, with the kernel carried over a link and an agent engine of its own; its tests run it
//! through `harnix_pkg_port::rpc::Loopback`.
//!
//! A package's own HTTP (`host.http-request`) is judged against its `net` here, and handed to
//! the product to send (`http.rs`).

mod bridge;
mod host;
mod http;
mod idle;
mod placement;
mod turns;

pub use bridge::Stats;
pub use host::{Host, HostOptions};
/// What a package's HTTP is handed to, once judged here: the product's, which sends it.
pub use harnix_pkg_vm::{HttpFetcher, HttpRequest, HttpResponse};
/// The engine every VM of a host runs on (`Host::engine`).
pub use harnix_pkg_vm::WasmEngine;

/// What a package keeps under its run directory — its files under `data/` and its key-value
/// store under `kv/` — measured as its quota measures its files: symlinks not followed, and `None`
/// past as many entries as no quota allows. For a package that is not running; one that is
/// reports it in its health (`storage_bytes`), counted as it writes.
pub fn data_bytes(run_dir: &std::path::Path) -> Option<u64> {
    Some(harnix_pkg_vm::dir_bytes(&run_dir.join("data"))? + harnix_pkg_vm::dir_bytes(&run_dir.join("kv"))?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_an_application_keeps_is_its_data_and_its_store_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path();
        std::fs::create_dir_all(package.join("data/sub")).unwrap();
        std::fs::create_dir_all(package.join("kv")).unwrap();
        std::fs::create_dir_all(package.join("1.0.0")).unwrap();
        std::fs::write(package.join("data/sub/a"), [0u8; 10]).unwrap();
        std::fs::write(package.join("kv/b"), [0u8; 5]).unwrap();
        std::fs::write(package.join("1.0.0/package-file"), [0u8; 100]).unwrap();
        std::fs::write(package.join("install.json"), [0u8; 50]).unwrap();
        assert_eq!(super::data_bytes(package), Some(15));
        assert_eq!(super::data_bytes(&package.join("absent")), Some(0));
    }
}
