//! The syntax check on a script part when it is saved: whether it parses as a module that exports
//! its function as default. It needs the script runtime, so it has content only with `script`;
//! without it the validator says plainly that a definition's script gates cannot run.

/// What is wrong with a script's text as a module; empty when it may be saved.
#[cfg(feature = "script")]
pub(crate) fn problems(source: &str) -> Vec<String> {
    use rquickjs::loader::{ImportAttributes, Loader, Resolver};
    use rquickjs::module::Declared;
    use rquickjs::{Ctx, Module};

    // Declaring a module loads what it imports; whether those files exist is the loader's to say
    // when it runs (a run pins them), so here any import is given an empty module.
    struct AnyImport;
    impl Resolver for AnyImport {
        fn resolve<'js>(&mut self, _: &Ctx<'js>, _: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
            Ok(name.to_string())
        }
    }
    impl Loader for AnyImport {
        fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, Declared>> {
            Module::declare(ctx.clone(), name, "export default 0;")
        }
    }

    let Ok(runtime) = rquickjs::Runtime::new() else { return vec![] };
    runtime.set_loader(AnyImport, AnyImport);
    let Ok(context) = rquickjs::Context::full(&runtime) else { return vec![] };
    context.with(|ctx| match Module::declare(ctx.clone(), "gate.js", source) {
        Ok(_) => {
            if source.contains("export default") {
                vec![]
            } else {
                vec!["a gate script exports its function as default (`export default function (input, flow) { … }`)".into()]
            }
        }
        Err(e) => vec![format!("not a module: {}", message(&ctx, e))],
    })
}

#[cfg(feature = "script")]
fn message(ctx: &rquickjs::Ctx<'_>, e: rquickjs::Error) -> String {
    if let rquickjs::Error::Exception = e {
        let caught = ctx.catch();
        if let Some(ex) = caught.as_exception() {
            let m = ex.message().unwrap_or_else(|| "uncaught exception".into());
            return match ex.stack().filter(|s| !s.trim().is_empty()) {
                Some(stack) => format!("{m}\n{}", stack.trim_end()),
                None => m,
            };
        }
    }
    e.to_string()
}

/// The line a definition gets for each script gate (a script part) when this build cannot run one; a
/// `foreach` script is evaluated by the host (`WorkItem::Items`), so it is not said here.
#[cfg(not(feature = "script"))]
pub(crate) const NO_RUNTIME: Option<&str> = Some("this build has no script runtime (feature `script`): a script part cannot run");
#[cfg(feature = "script")]
pub(crate) const NO_RUNTIME: Option<&str> = None;

#[cfg(all(test, feature = "script"))]
mod tests {
    use super::problems;

    #[test]
    fn a_script_is_checked_as_a_module_before_it_is_saved() {
        assert!(problems("export default function () { return {verdict: 'pass'}; }").is_empty());
        assert!(!problems("export default function ( {").is_empty());
        assert!(!problems("function check() {}").is_empty());
    }
}
