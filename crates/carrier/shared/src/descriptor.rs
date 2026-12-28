//! A package's descriptor, from what was installed and consented to, made once for both carriers:
//! each `[[method]]` answered by the carrier's handler, its topics, its spaces, its tools from
//! `[[tool]]`, its interface's files as a route, trusted by the consent its component recorded. How
//! a method reaches the package is the carrier's, given as `forward`.

use std::sync::Arc;

use harnix_ext::engine::ToolSpec;
use harnix_ext::http::RouteHandler;
use harnix_ext::{
    Access, DefaultInstance, DescriptorBuilder, ExtId, ExtensionDescriptor, MethodHandler, PackageCarrier, RpcError, Trust,
};
use harnix_pkg::acquire::refused;
use harnix_pkg::manifest::Manifest;
use harnix_pkg_port::{Registration, SpaceDecl, ToolDef};
use serde_json::json;

/// Who may call one of a package's methods: the subjects it names, and always the package itself
/// and the kernel. A name that is none of them is refused rather than read as one: the manifest
/// checks it, but a registration may come from over a link or a wire, and an unknown subject must
/// not open a method to anybody.
pub fn access(package: &ExtId, method: &str, subjects: &[String]) -> Result<Access, RpcError> {
    let mut access = Access::kernel().with_extension(package.clone());
    for subject in subjects {
        access = match subject.as_str() {
            "device" => access.with_device(),
            "extension" => access.with_extensions(),
            "kernel" => access,
            "flow_gate" | "flow_step" => access.with_extension(ExtId::native("flow").expect("native flow")),
            other => {
                return Err(refused(format!(
                    "`{package}.{method}` names the subject `{other}`, and a method's subject is `device`, `extension`, `kernel`, `flow_gate` or `flow_step`"
                )))
            }
        };
    }
    Ok(access)
}

/// Where a package's inbound routes are served, under `/ext/<id>/`.
pub const ROUTE_PREFIX: &str = "route";

/// A package's tools as the descriptor lists them, from its manifest's `[[tool]]`.
pub fn tool_specs(package: &str, tools: &[ToolDef]) -> Vec<ToolSpec> {
    tools
        .iter()
        .map(|t| {
            let schema = serde_json::from_str(&t.input_schema).unwrap_or_else(|_| json!({"type": "object"}));
            let mut spec = ToolSpec::new(&harnix_pkg::tool_name(package, &t.name), &t.description, schema).source(&format!("ext:{package}"));
            if t.read_only {
                spec = spec.read_only();
            }
            spec
        })
        .collect()
}

/// One `[[space]]`, its sessions on the package's own engine when it has one.
fn space_on(package: &str, space: &SpaceDecl, engine: Option<&str>) -> SpaceDecl {
    let Some(engine) = engine else { return space.clone() };
    if let DefaultInstance::Fixed(named) = &space.instance {
        if named != engine && named != harnix_ext::MAIN_INSTANCE {
            tracing::info!(package = %package, space = %space.id, instance = %named, "its space's sessions are on its own engine, not the instance its manifest names");
        }
    }
    let mut on = space.clone();
    on.instance = DefaultInstance::Fixed(engine.to_string());
    on
}

/// What a package serves over HTTP under `/ext/<id>/`: its interface's files, and its declared
/// `[[route]]`s when it has any.
pub struct Routes<U> {
    pub ui: U,
    pub inbound: Option<crate::routes::Inbound>,
}

/// What was installed and consented to: the version, and the calls it may make.
pub struct Consented<'a> {
    pub version: &'a str,
    pub calls: Vec<String>,
}

/// The package's descriptor, from what was installed (`consented`, `manifest`) and registered
/// (`r`), consented to as `carrier`. `forward` makes the handler of one method from the package's
/// id and the method's name; `ui` serves its interface's files. With an engine of its own
/// (`engine`, the instance it is adopted as), its spaces' sessions are there, whatever instance
/// its manifest names.
pub fn descriptor(
    consented: Consented<'_>,
    manifest: &Manifest,
    r: &Registration,
    carrier: PackageCarrier,
    forward: impl Fn(&str, &str) -> Arc<dyn MethodHandler>,
    routes: Routes<impl RouteHandler>,
    engine: Option<&str>,
) -> Result<ExtensionDescriptor, RpcError> {
    let id = ExtId::package(&r.package).map_err(|e| refused(e.to_string()))?;
    // Before anything is registered.
    let accesses = r.methods.iter().map(|m| access(&id, &m.name, &m.subjects)).collect::<Result<Vec<_>, _>>()?;
    let ext_manifest = harnix_ext::Manifest::new(&r.package, consented.version)
        .title(manifest.package.title.as_deref().unwrap_or(&r.package))
        .disclosure(manifest.package.description.as_deref().unwrap_or_default());
    let mut d = DescriptorBuilder::new(id.clone(), ext_manifest, Trust::consent(consented.calls, carrier));
    for (m, access) in r.methods.iter().zip(accesses) {
        d.method(&format!("{}.{}", r.package, m.name))
            .access(access)
            .describe(&m.description)
            .with(forward(&r.package, &m.name));
    }
    for topic in &r.topics {
        d.topic(&format!("{}.{topic}", r.package)).access(Access::device().with_extension(id.clone()));
    }
    for space in &r.spaces {
        d.space(space_on(&r.package, space, engine));
    }
    for spec in tool_specs(&r.package, &r.tools) {
        d.tool(spec);
    }
    d.route("ui", Access::device(), routes.ui);
    // Its `[[route]]`s, under `/ext/<id>/route/`: served to whoever sends a request, decided by
    // the handler from what the manifest declared (`routes::Inbound`).
    if let Some(inbound) = routes.inbound.filter(|_| !manifest.routes.is_empty()) {
        d.route(ROUTE_PREFIX, Access::device(), inbound);
    }
    Ok(d.build())
}
