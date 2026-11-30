# Harnix native extensions: building applications on Harnix in Rust

[中文](harnix-ext.md)

> Audience: people building products on Harnix (Helm, IPDrun, Grabix, and applications to come).
>
> This is the documentation for **native extensions**: writing an extension in Rust and assembling Harnix into a product. Native extensions are all of mode 1 (a pure-Rust application),
> and also the product's own half of modes 2 and 3: the product's own domain logic is written as native extensions, and third-party things are installed as extension packages.
> For choosing among the three modes, see [application development](app-development.md); for how to write an extension package (a WASM extension), see [extension packages](harnix-ext-package.md);
> for the Harnix app that ships with Harnix (home, sessions, projects), the flow space and the diagnostics in settings, see [Harnix app](harnix-app.md).
>
> The document has two parts. **Part one (§1–§14) is the guide**: how, and why. **Part two (§16 onward) is the interface reference**: the shape of every type, method,
> profile key, command-line switch, directory, wire method and topic, and contribution point, plus the gaps to know about when migrating. The guide links into part two when it reaches an interface and does not repeat it.
>
> **This English edition covers part one only.** Part two is in the [Chinese edition](harnix-ext.md); every reference below to §15 and above (for example §17.2, §22.5, §26) points into it.
>
> The examples are real signatures: `examples/hello-app` is a complete example that compiles and has tests (its greeter is a model with all three parts: B in `app/`, A in `agent/`, C in `ui/`; the A part also has a Rust tier of native `Tool`s (with permissions), `ToolHook`s and `SceneLayer`s, in `engine_pieces` in `app/src/main.rs`), and `templates/app` and
> `templates/desktop` are starter templates. `crates/testapp` is a **test fixture**: extensions the LIVE suite drives, some of which fail on purpose, used to verify how the interfaces behave; it is not an example to copy. Terms follow the [glossary](glossary.md). For why the shape is what it is, see [concept and architecture](concept_and_architecture.md).

### The three parts of an extension

An extension is **one identity** (grants and audit are recorded under it) with at most **three parts**, in any combination. The chapters of part one are organized by part:

| Part | What it is | This document | Counterpart in an extension package | Interface reference |
|---|---|---|---|---|
| **B, the backend part** | Business logic, data, and interworking with Harnix and Agix: `Extension` + `Registrar` (native) or a WASM component | §5 (sessions, §7, are its main object) | [extension packages](harnix-ext-package.md) §4 | §17, §18, §21 |
| **A, the Agent part** | An Agix plugin: prompts and scenes, skills, agent types, scripts and hooks, `[[command]]`, `[[function]]`, `[[mcp]]`, `x-harnix-*`; a native extension also has a Rust tier | §6 (selection table §6.4, hook order §6.5) | same, §5 | §17.3 |
| **C, the frontend part** | Contribution points in the workbench: a UI package compiled into the shell (native), modules loaded into the page, iframe surfaces and inline points (extension packages) | §8 | same, §6 | §22 |

The carrier (native, WASM in-process, WASM process) exists only in B; the three modes change only where B runs (the "three parts × three modes" table in [application development](app-development.md) §0).
There is only one direction: Harnix calls Agix. **An Agix plugin never calls Harnix**: there is no host JS library and no callback. If A needs to read host state, write the native Rust tier; if host data must get into A, B hands it over through `engine.*`.

---

## 1. What Harnix is

**Harnix is the common base for Agent applications**: a framework, plus a set of first-party extensions built with it (the Harnix app's home, sessions space and projects space,
observability, settings, devices, and so on). The product you build is another set of extensions on the framework, made the same way as the first-party ones, only bigger.
Your application knows only Harnix: one submodule `harnix/` in the repository, one crate `harnix` in code (and the `@harnix/*` packages on the frontend).
The Agent engine comes in with Harnix: you do not add it separately, pin its version, or reach for it directly.

| Layer | What it handles | Do you change it |
|---|---|---|
| **Harnix** (including the Agent engine it brings) | The turn loop, tools, permissions, context, compaction, Agix plugins; holding and catching up sessions, multiple devices, authorization, transport, the shell, spaces, instance management | Do not fork. If something is missing or broken, file a Harnix issue (§2.1); make shared changes in the `harnix/` submodule and push them back |
| **Your application** | Domain services, databases, product panels, scenes and native tools, branding | All yours |

At runtime it is organized in four layers:

```text
Harnix process
 ├─ instance main (in-process)       ← unit of isolation: data root, settings, provider, MCP, plugins, scenes
 │   ├─ session a                    ← one turn loop, at most one turn at a time
 │   │   └─ background tasks: sub-agents, background shells, scheduled wakeups...
 │   └─ session b
 ├─ instance research (in-process, built by your extension from a template, with your native tools)
 └─ instance sandbox (daemon, another process on this machine, fully independent configuration)
```

The interface has three columns: the left column holds the entrances to spaces and their items, the centre is the conversation shared by all spaces, and the right column is the current space's tabs.
**A space has three parts, in any combination**:

| Part | What you write | Where it runs |
|---|---|---|
| Frontend | React components + registration (one UI package) | Browser |
| Backend | A Rust `Extension` | Inside the Harnix process |
| Agent | Native tools and scene layers (through the extension's `engine()`, types taken from `harnix::engine`); or an Agix plugin (a runtime package) | In an instance |

**A few things are fixed, you cannot change them, and you should not want to**: the channel semantics of transport, authorization (deny by default), the hub (the sole holder of sessions;
"the hub always subscribes before any client"), and the assembly order. These are exactly where "a refresh loses nothing, multiple devices agree, and a turn does not hang on a connection" come from.

**An extension is one concept with three carriers**: native (this document: Rust compiled into the binary, trusted by origin), WASM in-process (mode 2, the default), WASM process (mode 3, optional).
The latter two are extension packages, registered on their behalf by the first-party extension `packages`, and their authority comes from a person's consent; they register into the same route table.
To let others install things into your product (third-party tools, interface, backend logic), see [application development](app-development.md) and [extension packages](harnix-ext-package.md):
the binary Harnix itself ships includes mode 2 by default; your product gets it with `harnix::first_party::standard_with(..)` or by listing `packages` itself.

## 2. What goes in the application, and what goes into Harnix

> **Only what cannot be built on the public contract, or would break a Harnix invariant if built, goes into Harnix.**

Two applications both needing it does not mean it belongs in Harnix. Build it in your application first with the extension interface; once two implementations prove to be the same shape, propose
moving it into Harnix.

| Example | Where | Why |
|---|---|---|
| Trading, watchlists, requirement specs, workstations, xflow | Application | Domain things |
| A general flow engine: stations, work items, exit conditions, rework, leases | Harnix's optional first-party extension `harnix-ext-flow`, present only if the application lists it | The IPDrun and XOps implementations are the same shape; flow **definitions** and domain stations stay in the application. A station's session can land on any instance, template instance, space and model, deliver through structured output, and be limited in writes by permission rules. Harnix's own binary includes it; the `harnix` facade does not (§23) |
| sqlite run state, git primitives, code scanning | Application | An extension picks its own library and manages its own data |
| Approval cards (a trade needs a person's nod) | Application | The extension interface is enough; see §10.1 for how |
| MCP server, role tokens | Application | Harnix does not provide them for now; see §10.4 |
| Headless sessions, tap, OnBusy | Harnix | They share queueing and `seq` with clients and cannot be built outside |
| The mapping between sessions and spaces | Harnix | Writing one each would mix sessions up |
| A generic UI component missing a switch | Harnix (push back) | Part of the contract |

### 2.1 Problems and requests: file only Harnix issues

When a capability is missing or you hit a defect, wherever it ends up landing, file it in [Harnix's GitHub issues](https://github.com/harnixai/Harnix/issues):
title `<project>-NN: one sentence`, labelled with your project, and a body that states the symptom or need (with code locations), the interface you want, and how to verify it.
Which layer implements it, whether the engine changes, and which version it lands in are Harnix's call; once it lands, the issue gets a reply with the commit and version tag, and you get it by upgrading the `harnix/` submodule.
An application does not track the engine's version and does not branch on the engine's side.

## 3. What an application repository looks like

```text
<app>/
├── Cargo.toml              workspace root, the only lock file
├── Cargo.lock
├── harnix/                 submodule → Harnix (the only submodule; --recursive brings everything it depends on)
├── app/                    bin crate: main.rs has App::builder()…
├── spaces/
│   └── <x>/
│       ├── backend/        Rust crate implementing harnix::ext::Extension (optional)
│       ├── agent/          native tools and scenes; can be merged into backend (optional)
│       └── ui/             pnpm package: React components + register() (optional; the template ships spaces/hello/ui)
├── pnpm-workspace.yaml     packages: spaces/*/ui (does not include harnix/ui/packages/*, see below)
├── pnpm-lock.yaml          the application's own lock
├── .gitignore
├── profiles/<app>.toml
└── scripts/build.sh        pnpm build → cargo build
```

**There is only one submodule, `harnix/`.** What it depends on (including the Agent engine) it brings itself; `git submodule update --init --recursive`
fetches everything at once, and the version is always the one this Harnix release was tested with. Whichever layer a change you need belongs to, file a Harnix issue (§2.1).

**Two pnpm workspaces, disjoint.** `harnix/` uses its own (`pnpm --dir harnix install`; the shell is built there, and Vite
dedupes `react`, `@harnix/react` and `@harnix/core` to the shell's copy); the application root's own workspace takes only `spaces/*/ui`
and the test packages, `@harnix/react` comes in as `link:../../../harnix/ui/packages/react`, and the `react` version is written the same as Harnix's.
The fallback is for the root workspace to take `harnix/ui/packages/*` and install once.
Doing it this way, three more points to know:

- Install on both sides: the template's `scripts/build.sh` first runs `pnpm --dir harnix install`, then `pnpm install` when the application root has a `pnpm-workspace.yaml`, and only then builds the shell —
  the shell build has to resolve a space's imports (third-party packages too) from the application's workspace.
- Type checking: `@harnix/react`'s `exports` point to `.ts` sources and the application's `tsc` checks them too, so the application's tsconfig needs
  `allowImportingTsExtensions` (inheriting `harnix/tsconfig.base.json` gives it; add it yourself if you inherit your own base).
- Two copies of React in component tests: see §12.

Three things to know on the Cargo side:

1. The application's workspace takes `harnix/crates/*`, `harnix/crates/ext/*` and `harnix/crates/carrier/*` as **members**,
   with `exclude = ["harnix/agix", "harnix/crates/ext", "harnix/crates/carrier", "harnix/crates/testapp"]`:
   because crates sit behind the two layers `ext/` and `carrier/`, writing only `harnix/crates/*` is not enough, and Cargo would treat `crates/ext`, which has no manifest, as a member and fail.
2. The root `Cargo.toml` has a marked block generated by `harnix/scripts/sync-app-deps.mjs`; **do not edit it by hand**. It points the
   dependencies Harnix's crates need at paths relative to the application root. Run it again after upgrading Harnix. Your own crates only write
   `harnix = { workspace = true }` and need no other name from that block.
3. `[profile.release]` and `[patch]` are written in the application root; those in Harnix's root directory do not take effect for you. The template already has them.

**The profile is the half of a product that can be decided without writing code**, one per product (`profiles/<app>.toml`):

| Section | What it decides |
|---|---|
| `[brand]` | Who the product is: name, icon, the program's own directory `~/.<product_id>` (§5.4, §8.6) |
| `[shell]`, `[ui]` | A few behaviors of the shell; where the interface comes from, and whether extension packages' interface enters the page (§13) |
| `[extensions]` | `off`: turn off a linked-in extension, withdrawing its rows with it; `default_space` |
| `[engine]` | The scene and model of the `main` instance |
| `[[instances]]`, `[[instance_templates]]` | Fixed instances; templates the interface can build instances from (§6.2) |
| `[ext.<id>]` | Your extension's own section, read by `Extension::Config`; secrets are written only as references (`{ credential = "helm/quote-api" }`) |
| `[ext.packages]`, `[ext.plugins]` | The extension package host (store, developer mode, carrier, sandbox), and the interface modules of Agix plugins |
| `[transport]` | How to listen |

All keys, defaults and examples are in §18. **Every section has one owner**: a section with no owner, or a key in a section that is not recognized, refuses startup and names the line;
the content of `[ext.<id>]` is read by that extension's `Config` type, and your extension may choose to reject unknown keys (first-party ones always do).

## 4. Getting started: build an application from the template

1. In a Harnix checkout run `node scripts/new-app.mjs <name> <dir>`: it copies `templates/app`, renames `myapp` to <name>, writes the profile's `[brand]`, generates the dependency block, and prints the commands to type next;
   then in <dir> run `git init`, `git submodule add` to add `harnix/`, and `git submodule update --init --recursive`.
   (The manual way: copy `harnix/templates/app` and rename it yourself.)
2. After adding `harnix/`, run `node harnix/scripts/check-pins.mjs .`; when you change Harnix's version, run `node harnix/scripts/sync-app-deps.mjs .` again.
3. `scripts/build.sh`, then `./target/release/<app> --profile profiles/<app>.toml`.
4. Open the startup link and you see the interface of the first-party extensions you listed in `main.rs`: the template lists `harnix::first_party::standard()` —
   the Harnix app's three spaces, home, sessions and projects ([Harnix app](harnix-app.md)), with the avatar as settings.
   The flow space at the bottom appears only if you list the `flow` extension (§23).
5. The template brings one space: `spaces/hello/ui` (interface entry `src/index.tsx`), plus the application's own pnpm workspace
   (`pnpm-workspace.yaml`, `pnpm-lock.yaml`) and `.gitignore`. Rename it, or add another under `spaces/`, and add the backend in
   `app/src/main.rs` with `.extension(...)`; the interface entry `spaces/<x>/ui/src/index.tsx` is wired into the build automatically by the template's `scripts/build.sh` (§8.2).
6. Write `[brand]` in the profile; to drop a first-party extension, either do not list it or use `[extensions] off = ["observability"]`.

## 5. The backend part (B): writing an extension

> B is an extension's business logic and data, and its interworking with Harnix and Agix. What it gives the Agent is tools and event hooks (§6.1, §6.5); it **does not touch prompts** — prompts belong to A (§6).
> The carrier is only here: native (this chapter), WASM ([extension packages](harnix-ext-package.md) §4).

### 5.1 The smallest extension

```rust
use harnix::prelude::*;
use serde::Deserialize;

#[derive(Default)]
pub struct Watchlist;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    db: String,
    quote_api_key: Option<CredentialRef>,  // { credential = "helm/quote-api" }; it has no Default, so an absent value needs Option
}

struct State { db: Db, key: Option<harnix::Secret> }

#[derive(Deserialize)]
struct ListParams { filter: Option<String> }

#[harnix::async_trait]
impl Extension for Watchlist {
    type Config = Config;                  // [ext.watchlist]; write () if there is no configuration

    fn manifest(&self) -> Manifest {
        Manifest::new("watchlist", env!("CARGO_PKG_VERSION"))
            .disclosure("Reads and writes watchlists; provides the \"watchlist\" space")
    }

    fn register(&self, r: &mut Registrar<'_, Config>) {
        // full name watchlist.list; by default nobody may call it, here it is given to devices
        r.method("list")
            .access(Access::device())
            .describe("List watchlists")
            .schema(serde_json::json!({"type": "object"}))   // optional, shown on the diagnostics page
            .handler(list_groups);                           // params are deserialized by type; a mismatch returns INVALID_PARAMS
        r.topic("groups").published();                       // watchlist.groups; pushes whole-value snapshots
        r.topic("job").param("job_id").published();          // with a parameter: one value per set of parameters
        r.space(SpaceDecl::new("watchlist"));
    }

    async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
        let cfg: Config = cx.config()?;                                  // [ext.watchlist]
        let key = match &cfg.quote_api_key {
            Some(r) => Some(cx.credentials().get(&r.credential).map_err(anyhow::Error::msg)?),
            None => None,
        };
        let db = Db::open(cx.data_dir().join(&cfg.db))?;                // the data directory is your own
        cx.provide(State { db, key });                                   // handlers use call.state::<State>()
        cx.topics().publish("groups", serde_json::json!({}), Vec::<Group>::new()).await?;
        Ok(())
    }
}

async fn list_groups(call: Call, p: ListParams) -> Result<Vec<Group>, RpcError> {
    call.state::<State>()?.db.groups(p.filter)
}
```

```rust
// app/src/main.rs
fn main() -> anyhow::Result<()> {
    harnix::App::builder()
        .name("helm", env!("CARGO_PKG_VERSION"))
        .extensions(harnix::first_party::standard())
        .extension(watchlist::Watchlist::default()).ungranted()   // ungranted if it needs no privilege; otherwise .grant([...]), see §5.2
        .extension(trade::Trade::default()).ungranted()
        // .credentials(MyKeychain)       // reads environment variables by default
        .run()
}
```

### 5.2 The whole of `Extension`, and capabilities

The trait's functions fall in two kinds (when each is called and what it does is in §17.2):

- **`manifest` and `register`** only **declare** what the extension has: each is called once and should have no side effects. An extension package's description is assembled by `packages` from its manifest;
  a native extension's description is whatever `register` says — the same `ExtensionDescriptor`, the same host path.
- **Lifecycle functions** (`migrate`, `start`, `stop`) do things.

**Startup order**: register (grants are checked at the same time) → `migrate` in order → build instances → `start` in order → begin serving. So inside `start` the instances already exist and the listener is not yet open.

**Exit**: Harnix handles SIGINT and SIGTERM itself and takes one common shutdown path, calling `stop` in reverse order. An extension must not install its own SIGTERM handler in `start`: both would receive the signal,
and the extension's would take the process down ahead of `stop`.

**A failure affects only you**: a registration conflict, a failed `migrate`, a failed `start` each disable only this extension and its methods, routes,
spaces and instances; the rest start as usual, and the reason is written on the diagnostics page. So do not swallow errors in `start`: return `Err` and let the diagnostics page say it clearly.
Engine contributions already handed to `main` cannot be taken back and stay until the next start, which the diagnostics say.

**`ExtensionContext` is everything an extension gets**: configuration, data directory, credentials, topics, calling methods through the same admission point under the identity `ext:<id>`, sessions (§7) and instances (§6),
and the address the process listens on (the full table is in §17.5). It does **not** have the hub, an `EngineLink` straight to an instance, or the route and grant tables: every session operation goes through the hub, which is exactly why
"a refresh loses nothing, multiple devices agree" holds for extensions too.

**Diagnostics**: `harnix.extensions` (each extension's trust, carrier, version, grants, row count, reason for being disabled) and `harnix.diagnostics` (each row's owner, who can call it, scope, schema)
are the first place to look when troubleshooting an extension; an `[ext.<id>]` in the profile with no matching extension (a misspelled section) also shows up there.

**Capabilities: a privilege is a named grant; there is no "first-party" class and no privilege given by id.**

- An extension writes in `Manifest::requires([...])` the capabilities it **must** have, and in `optional([...])` those it is better with (if not granted, degrade by `cx.grants().has(..)`).
  The product grants at assembly with `.extension(e).grant([caps::...])`, or with `.ungranted()`.
- **Checked at startup; a violation refuses startup** and names the extension and the capability: every item of `requires` must be granted; a grant must be in the kernel catalog (`harnix::caps`) or a `native` item declared by some linked-in
  extension, and must be in `requires` / `optional` — an extra privilege is an invisible privilege.
- The kernel catalog is listed in §17.4; for a new capability, declare it in `Manifest::defines(CapabilitySpec::new("<id>.<name>", disclosure))`, require it on your own rows with `Access::capability(..)`,
  and grant it as usual at assembly. Example: IPDrun's `billing` declares `billing.charge` and lets only extensions holding it call certain methods, without changing Harnix.
- Capabilities are checked in only three places: the router (`Access::requires`), the services of `ExtensionContext` (checked at call time; a missing one answers `REFUSED`, with `data.capability` naming the item),
  and the instance registry's owner check.
- **A device itself never has capabilities.** When a device calls your method, you call the kernel or engine under your own identity with your own capabilities; the two calls are each judged once, and in the audit trail they are one tree.
  `Manifest::disclosure` states what you do on the device's behalf.

### 5.3 Rules for methods, topics and routes

- Method names live under `<extension id>.*`, with parameters and return values carrying a schema. **A name's owner is the longest registered id that matches it as a whole prefix**: a native `example` and an extension package
  `example.showcase` cannot both be registered, and on conflict the native one wins.
- A topic pushes a **whole-value snapshot**, not increments. To subscribe per object, take a parameter: `trade.job { job_id }`. `.published()`: you push the whole value; `.computed(every, f)`: computed only when someone is subscribed, pushed only when it changes.
- **Who a row is open to is written on `Access`** (§17.4). A method is open to nobody by default. Two spellings to remember:
  - `Access::device()`: **devices (and the kernel) only**, not extensions. Every "decision a person makes through the interface" should be this: approval, granting, settings, pairing, system actions. Other extensions,
    extension packages and the engine cannot call it.
  - A row that extensions must call too: **write `Access::device().with_extensions()` explicitly**: `Access::extensions()` is extensions only, `Access::capability(c)` is only extensions holding capability c,
    and `Access::only(id)` is for one particular extension only.
  - A topic by default can be subscribed by devices and any extension.
  - An extension package is narrowed to its own space and cannot reach rows not open to extension packages; your rows are not open to them by default, unless you wrote `with_extensions()` and the row is in the consent record's `calls`.
- Your own routes hang under `/ext/<id>/`: `r.route(prefix, access, handler)`, wrapping an axum router with `harnix::ext::http::axum::router(axum::Router)`.
  Same origin as the interface, and admission goes through the same authorization (carrying the `credential` obtained in the handshake: `Authorization: Bearer …` or `?credential=`; on loopback the
  process token and the startup link's cookie are also accepted); all of an extension's routes share one `Access`. They **do not enjoy** the guarantees of topology independence and `seq` catch-up, so use them only when the Harnix channel does not fit
  (§9). `r.static_dir(prefix, dir, access)` serves a read-only directory.

### 5.4 Data and migration

Harnix only decides when to migrate and what to do on failure, not what to migrate with. The database, the migration tool and the connection pool are your choice. Your data lives in
`cx.data_dir()` (`~/.<product_id>/ext/<id>/data/`), separate from Harnix's ledger. `migrate` migrates **your own** data, not Harnix's.
There is no `--dry-run` and no backup hook; if you want them, do them in your own `migrate`.

**Directory rules** (decided by the maintainer on 2026-10-26):

- The program's own configuration and state (tokens, devices, `kernel/spaces.json`, `kernel/instances.json`, instance data roots, each extension's
  `data_dir`) live in `~/.<product_id>`, which is `~/.harnix` if `[brand]` is not configured; `HARNIX_STATE_DIR` can move it.
- The project root (choosing a project starts here, new projects are built here) is `cx.projects_dir()`: `~/Documents` by default, changeable by `--data-dir` / `HARNIX_DATA_DIR`.
  Documents holds only projects, no hidden directories.
- Within a project, the project's own data and configuration always go in the project data directory `<project>/.harnix/` (the engine's project layer is here too), with no other directory opened. For a branded application it is
  `<project>/.<product_id>/` (`[brand] project_dir` can name it otherwise, §18), used by the engine, Harnix and extensions: an extension reads the name from `cx.product().project_dir()`
  and gets the path from `cx.product().data_dir_of(project)`, never hard-coding `.harnix` (`harnix::engine::PROJECT_DIR` is just Harnix's own name).
  The engine occupies settings, agents, hooks, rules and so on in it; the data of this machine and this user (memory, scratchpad, `teams/`, telemetry, over-long tool results) is all under `state/`,
  and in `.gitignore` it maintains only the three lines `state/`, `settings.local.json`, `mcp.local.json`; an extension uses its own subdirectory (flows use `runs/` and `flows/`, siblings of `state/`).
  `state/<product_id>/` is reserved by the engine for the product and this Harnix version does not use it. A command in the sandbox can write here only the engine's `state/scratchpad/` and `state/memory/`;
  extensions' subdirectories are written by the extension itself (the host process). The engine's worktrees are not here but in `.wkts/` at the repository root.

## 6. The Agent part (A)

A is what an extension hands to the Agent: changing prompts, adding skills and agent types, commands for the model and for people, and hooks on tool calls and prompt assembly. It has two tiers:

| Tier | What it is | Where to write it | Can it read host state |
|---|---|---|---|
| **Rust tier** | A Harnix-shaped "Agix Rust plugin": `SceneLayer`, `Tool`/`ToolProvider`/`ToolHook`, `PromptGate`; executes in this process | Native extensions only, §6.1 | Yes |
| **Package tier** | An Agix plugin package: QuickJS scripts and hooks, skills, agent types, `[[command]]`, `[[function]]`, `[[mcp]]`, the host's `x-harnix-*` sections | A native extension brings one with `EngineContribution::agent_package`, as a plugin the host ships; the `agent/` of a `.hxext`; a separately installed Agix plugin is an extension with only an A part. §6.3 | No |

- **The direction is only Harnix → Agix.** Scripts, commands and functions in an Agix plugin cannot call Harnix: no host JS library, no callback. For A to read host state (sessions, settings, an extension's own data) only the Rust tier works; for B to drive A, use `engine.plugin.call` to call its `[[function]]` (§6.3).
- **Scope.** An A part currently applies to every session of the instance it is in; narrowing it to the extension's own space waits on harnixai/Agix#100. Skills are already given per space ([extension packages](harnix-ext-package.md) §5).
- Which mechanism to choose is in §6.4, and the order of the hooks on a tool call in §6.5. §6.2 (instances) is about giving a space an instance; both tiers of A are installed in instances.

### 6.1 The Rust tier: adding native tools and scenes to `main`

In an extension's `register`, `r.engine()` gives an `EngineContribution`, which holds what is to go to the `main` instance. The types are Harnix's own words, taken from `harnix::engine`,
with **no Agix types**, and no extra dependency to add:

| What to write | Type |
|---|---|
| Native tool | `harnix::engine::Tool` (`spec()`, `permission()`, `call(ToolCx, Value)`), `ToolSpec`, `ToolOutput`, `ToolError`, `Permission` |
| Provide tools to every session of an instance | `harnix::engine::ToolProvider` (`tools()`, optional `hooks()`, optional `changes()`, all without parameters: the tool set is per instance, not per session) |
| Interception before a tool call | `harnix::engine::ToolHook`: `HookDecision::{Proceed, Block, AddContext}`; `ToolCallFacts` carries `name()`, `input()`, `session_id()`, `depth()`, `cwd()` |
| Scene | `harnix::engine::SceneLayer` (built on a base like `SceneBase::builtin("harnix")`: `.prompt(..)`, `.tool(..)`, `.interactive(..)`, `.requires_project(..)`, `.auto_name(..)`, `.prompts_from(source)`); `PromptText::plain(..)`/`cached(..)`, `.with_source(..)`/`.source()` |
| Intercept a person's message | `harnix::engine::PromptGate`: `PromptDecision::{Proceed, Block}` |

The complete example is `examples/hello-app` (`engine_pieces` in `app/src/main.rs`: a native tool with `Permission::Ask`, a `ToolHook` that blocks `rm -rf`, a `SceneLayer`); `crates/testapp` is a test fixture and has a use of `PromptGate` (`Blocklist`).

```rust
fn register(&self, r: &mut Registrar<'_, ()>) {
    r.engine().scene(research_scene());
    r.engine().provider(Arc::new(QuoteTools::default()));
}
```

Harnix combines the contributions of several extensions in assembly order. `r.engine_everywhere()` is for **every in-process instance**: only tool providers (without hooks); scenes, gates, hooks and agent packages belong to `main` only, and putting them in `engine_everywhere` is refused at registration. **Engine contributions are native-only**: an extension package cannot contribute to the engine; it can only get into the product's instances through its manifest's `[[tool]]`
and `agent/` (see [extension packages](harnix-ext-package.md)).

There is no escape hatch to Agix's own types: contributions use only the words above, and Harnix absorbs engine changes.

These contributions all execute in **this process**: the engine (in-process or a spawned daemon) asks Harnix over its daemon link for tool execution and for the verdicts of hooks and gates, so behavior is the same on both carriers.
A few rules:

- **The tool set is per instance**: `ToolProvider::tools()` and `hooks()` take no session; the instance's engine asks once when it connects, and again each time `changes()` fires.
  Sessions created afterwards get the new tool set, and existing sessions stay as they are. Tool names must fit the engine's alphabet (letters, digits, `_`, `-`), and a session's own tools number at most 64.
- **A `ToolHook` sees the call before the permission check**; `ToolCallFacts` carries the session that made the call (`session_id()`; for a sub-agent's call, its own id), `depth()` (0 for a session a person opened, plus 1 for each level of sub-agent) and `cwd()`.
- **Where a tool works**: `ToolCx::project()` is the session's project; `cwd()` is the working directory of the session making the call — for a sub-agent the model started in a git worktree it is that worktree
  (`.wkts/<name>` at the repository root), and file reads and writes should follow it, otherwise it equals `project()`. A task a flow runs in a worktree (`workspace: worktree`) is not of this kind:
  its session is opened in that run's worktree to begin with (outside the project, under the flow extension's data directory at `worktrees/<run>`), `project()` is that worktree, and an extension package's tools reading and writing by `project()` also land in the worktree. `depth()` is the same as in hooks.
  The text of `HookDecision::AddContext` is handed to the model as a system-reminder after this call is let through and before the model's next step.
- **Permissions for host tools** are answered on the link by `Tool::permission`: `Allow` and `Deny` take effect directly, and for `Ask` the tool's own question (`Permission::Ask(text)`) is attached to the inquiry forwarded to the interface, which shows it.
- **Scene layers are expanded by the hub when a session is created**: the session is built on the layer's base scene, then gets `options.settings.prompt.append`, this session's own host tools, `attended` and `auto_name` added according to the layer.
  The tools of an unattended layer (`interactive(false)`) have nobody to ask: the session's host-tool entry carries `permit: "allow"`, allowing only this one tool and only in this session,
  and any layer's deny and ask rules still override it (an allow the session gives itself would be withheld by the engine, so it does not go through settings).
  `requires_project` is checked by the hub (a session without a project cannot be created); `PromptText::cached` is kept but has no effect (marked `#[deprecated]`, use `plain`; it will be removed with the next `EXT_API_VERSION` bump).
  Whether anyone answers can be set in two places: `interactive(bool)` on a layer and `BuiltinArgs::interaction(..)` on a built-in scene — the same thing (called `attended` after expansion); what the layer says is used (higher layers win), and the built-in scene's is used only if none says.
- **Prompt blocks carry a source**: `PromptText::with_source(..)` records a source on one block, and `SceneLayer::prompts_from(..)` records the same source on every block of a layer. The host records each block of an extension's layer as
  `harnix:<extension id>`, overriding what the extension wrote itself — the host says who contributed it; a layer handed straight to the engine link keeps the source it gave. The hub sends each block to the engine separately, and the block name is the source
  (the second block of the same name onward gets `.2`, `.3`…, and one with no source is called `scene`), the layer's blocks go from the lowest layer up, and the caller's own text (`session`) is last; the engine counts tokens per block,
  listed in the context as `host.<source>` (how the context tab labels sources is in [Harnix app](harnix-app.md) §6.1).
  **Tools of the same name in different scene layers must be the same object** (the same `Arc`): host tools are registered per connection and a name has only one executor; to share one across several layers, build it once.
- **A session's prompt** is changed through `harnix.session.setPrompt` (permission as for `setModel`); `engine.session.setPrompt` is the hub's alone, because the hub has to keep scene-layer text first.
- **The hub rejects `host_tools`, `skill_dirs`, `attended`, `auto_name`, `prompt` and `prompt_types` supplied by callers**: the hub fills these itself by scene layer and the space the session is in, and writing them in a session's `options` is an error; unrecognized fields are an error too.

#### Intercepting a person's message (`PromptGate`)

Before a person's words enter a turn, an extension can let them through or refuse them by its own rules; messages sent straight to a session through the shell (`harnix.session.send`) count too. Put it in `r.engine().prompt_gate(Arc::new(Policy))`:

```rust
use harnix::engine::{PromptDecision, PromptFacts, PromptGate};

struct Policy;

#[harnix::async_trait]
impl PromptGate for Policy {
    async fn inspect(&self, msg: &PromptFacts) -> PromptDecision {
        if msg.content().contains("rm -rf") {
            PromptDecision::Block("This kind of message is not accepted here".into())
        } else {
            PromptDecision::Proceed
        }
    }
}
```

- Order: after the settings layer's `UserPromptSubmit` hook, then in assembly order.
- `msg.delivery()` says whether the message starts a turn (`Turn`) or is fed into a turn already running (`Steer`, `on_busy: "steer"`).
- Refused when starting a turn: the turn ends without calling the model, `turn_complete`'s `stop_reason` is `stopped_by_hook` and `message` is the reason you gave,
  and `harnix.turn_settled`'s `outcome` has both as well.
- Refused on steer: that message does not enter the conversation and the turn runs to completion as usual; the client receives the event `user_message_refused { message_id, content, message }`
  (through `harnix.event`). It does not appear when no extension refuses.
- For both kinds of refusal the shell (the session state of `@harnix/core`) adds a line to the stream giving the reason, and the steer one is removed from "pending delivery" and does not become a person's message.
- Carrier: the gates of in-process and spawned instances both run in this process (through the daemon link); for it to take effect on spawned instances too, put it in the template's `contribute` (§6.2). An attached daemon is someone else's, and registers nothing.

### 6.2 Giving a space its own isolated instance

An instance can only be built from a template. **A template is declared by you in `register`** (`r.template(..)`); extensions and the interface both build from it, and Harnix records it in the ledger and
rebuilds uniformly after a restart.

```rust
fn register(&self, r: &mut Registrar<'_, ()>) {
    // in-process: can carry native contributions. Suits "this space needs an engine with trading tools"
    r.template(
        InstanceTemplate::in_process("research", EngineProfile::new().scene("research"))
            .contribute(|e| {
                e.scene(research_scene());
                e.provider(Arc::new(OrderTools::default()));
            }),
    );

    // daemon: crashes and resources are isolated too; for native contributions also write `.contribute(…)` (see below; tools and gates still execute in this process)
    r.template(
        InstanceTemplate::spawn("sandbox", EngineProfile::new().scene("general"))
            .data_root("sandbox/{name}")
            .ui()                            // allow the interface to build from it
            .max(4),
    );
}

async fn start(&self, cx: ExtensionContext) -> anyhow::Result<()> {
    // a template's full name carries the extension id prefix: `<extension>.<template>`. Idempotent: if this name was already built from this template, it returns directly
    cx.instances().ensure("helm.research", "helm-research", BTreeMap::new()).await?;
    ...
}
```

- **Who can build**: an extension can build from **its own** templates and the profile's templates; the interface can build only from `ui` templates, can fill only the parameters the template opens, and any extra one is refused.
  So do not make dangerous things template parameters (§13).
- **Instances are persistent**: ones built are recorded in the ledger and rebuilt uniformly after a restart; if the template is gone or the extension is disabled, the instance shows as `down` with the reason. Only `stop` deletes it from the ledger
  (the data root stays). `ensure` is idempotent and builds only one instance even concurrently, so you need no lock of your own.
- **A spawn instance is not usable right after `ensure`**: the daemon takes a fraction of a second to come up, and session calls in that time answer `INSTANCE_UNAVAILABLE`.
  If you will use it right away, use `ensure_ready`; for one already built and restarting or reconnecting, use `wait_ready`. Session-class calls themselves do not wait.
- **Native contributions are the same in-process and spawn**: write `.contribute(|e| { … })` on the template. The closure is called once **in this process**, and the contributions are registered with this instance's engine over the daemon link,
  so the closure can share memory with the extension, and `register` has no restriction of "must be re-runnable in another process". An attached daemon is someone else's: contributions on the template are not registered, only a warning is recorded.
- **An instance built from a template has its own data root**, so by default it cannot read the providers configured under "Settings → Models"; to have them, write `.inherit_providers()` on the template.
  If processes a session starts must be cleaned up when the instance stops, write `.reap_on_stop()`.

The rules and defaults of each builder method (the characters of a name, how `data_root` is written, the details of inheriting providers and reaping processes, how a daemon exits when it cannot find its template) are in §17.3.

To make a space use it by default: write `.instance("template:research")` in the space declaration (the first time a session is built in this space it is built from the template, and reused afterwards), or write the id of a fixed instance.

**Choosing a carrier**:

| What you want | Use |
|---|---|
| Native Rust tools, `ToolProvider` | In-process |
| MCP, credentials and plugins different from `main` | Either (several in-process ones are isolated from each other) |
| Crashes and memory isolated from Harnix | Daemon |

A daemon serves only one Harnix; do not let other clients connect to it too. A spawned daemon is watched by Harnix: if it dies it is relaunched,
the instance is `degraded` in the meantime, and sessions being viewed resync after it returns; when Harnix exits (even if killed with `kill -9`) it exits too.
When Harnix is killed and restarted at once in the same directory, the new daemon waits for the old one to finish up and release the lock on this instance's data root before building its engine, so two engines never write one transcript at the same time.
An attached daemon compares protocol versions during the handshake and goes `down` on a mismatch, with both versions in the reason.

**An instance used by only one space (an owned instance) has one rule**: an instance built for a space belongs to that space; calls that name it (creating a session, `harnix.session.move`,
all `engine.*` pass-throughs) are open only to its space, cross-space calls and the kernel, and the rest answer `SPACE_MISMATCH`, judged before any wake-up. An instance belonging to no space
(`main`, the profile's instances, ones an extension built via `instances().create`) can still be named by anyone as before. A native extension using a space-owned instance must claim that space through `cx.sessions().in_space(space)` (§7.1).

### 6.3 The package tier: Agix plugins (runtime packages)

A third-party extension for the Agent part can be an Agix plugin, installed into an instance, with capabilities and disclosure on the engine's side; the first-party extension `plugins` manages it. A plugin can bring:

| Content | Written in `plugin.toml` as | Used by |
|---|---|---|
| Prompts, scenes | `[scene]`, script points such as `prompt.block` | The model |
| Skills, agent types | `skills/`, `[[agent]]` | The model |
| Scripts and hooks | `[[script]]`: `tool.around`, `prompt.block`, `tool.result`... | The engine calls them on every call and every turn |
| Commands | `[[command]]` (tool `RunExt`, `/name` in the input box) | The model or a person |
| Functions the host can call | `[[function]]` | The host calls by name (`engine.plugin.call`, capability `engine.functions`; extension packages use `call-function`); they do not enter the model's tool list |
| MCP servers | `[[mcp]]` | The model |
| Host sections | `x-harnix-*`: `[[x-harnix-ui]]` (interface modules), `[x-harnix-flows]` (flow packs, §23) | Harnix reads them; the engine does not care |

The syntax and limits follow Agix's `plugin_packages.md` and `runext.md` and are not repeated here.

- **Two ways into an instance.** Users install through `plugins.*` (the source is the engine's); a native extension ships one with the binary:
  `r.engine().agent_package(AgentPackage::new("name").file("plugin.toml", ..).file(..))`. The host writes the files to `host-plugins/<name>/` under the instance's data root, and when the engine starts it installs them as a host plugin
  (`EmbedConfig.plugins`; for a spawned daemon, through `--plugin`); when listed it shows `source: "host"`, and it cannot be uninstalled or stopped through the protocol; changing it waits for the instance's next start.
  `r.engine().agent_package(..)` reaches only the `main` instance; a space's own instance (`InstanceTemplate`) must be given it in the template:
  `InstanceTemplate::contribute(|e| { e.agent_package(..); })`. Example: `examples/hello-app/agent/` (the `greet` command and the `phrase` function, which go with the greeter's template into its space's instance).
- **The input box's `/` menu** lists the commands of the instance the open session is in: those on `main` as in hello; those on a space's own instance are asked of that instance through `engine.commands.list {instance}` (its plugin commands, such as `greet`, are in it), remembered after being asked once, and asked again when skills change.
- **An Agix plugin does not call Harnix.** To use host data, B calls its function through `engine.plugin.call` (with or without a session; it counts as a host approval: what the session would ask is treated as allowed, while deny and plan still block).
- **Scope.** It applies to every session of that instance; narrowing to the extension's own space waits on harnixai/Agix#100.
- **Interface modules.** Harnix reads only the `[[x-harnix-ui]]` section in a package: the interface modules of contribution-point API 5 are precompiled ES modules that take `react` and
  `@harnix/react` from the page's import map (§22.6, example `tests/fixtures/packages/demo-rows-v2/`). An Agix plugin **cannot** add a space, nor add a tab to another
  space; `[ext.plugins] ui_modules = false` loads none at all.

If what you want is backend logic, your own methods and space, an isolated interface, that is an extension package; see [extension packages](harnix-ext-package.md).

### 6.4 Selection table: which mechanism to use on the Agent side

| What to do | Use | Notes |
|---|---|---|
| Change the prompt the model sees | `[scene]` / `prompt.block` (package tier); native: `SceneLayer` (Rust tier) | Prompts are only in A; B (WASM tools, events) does not touch them |
| Structured progress, advanced by a person or the model | `[[command]]` + `RunExt` | The command manages numbering, state and advancing, and the model only does what it says |
| The host calls a piece of logic by name | `[[function]]`: the host's `engine.plugin.call` (capability `engine.functions`); an extension package's backend uses `call-function` | Does not enter the model's tool list; write a separate `[[command]]` if the model needs it too |
| A stateful tool that needs `net` or `secret` | WASM `[[tool]]` (B, [extension packages](harnix-ext-package.md) §3.3) | QuickJS has no I/O and cannot reach the package's VM |
| An external system, another language, a resident process | `[[mcp]]` | Disclosure and capabilities are on the engine's side |
| A single-slot policy (one `PromptGate`, one scene layer) that must read host state | The native extension's Rust tier (`SceneLayer`, `PromptGate`, `ToolHook`) | Native only; extension packages do not have it |
| Guards, rewriting tool results, time limits | `[[script]]`'s `tool.around`, `tool.result` | To intercept before the tool and read host state, use `ToolHook` |

### 6.5 Hook order: who sees a tool call first

Several places can intercept or add words on one tool call. The order (a sub-agent's call and a skill's `` !`cmd` `` take the same path):

| Order | Hook | Where | What it can do | Basis |
|---|---|---|---|---|
| 1 | The settings layer's `hooks` (`PreToolUse`; command / prompt / http / agent) | Engine, Agix's settings | Block, add words, rewrite input | `agix/docs/hooks.md`, "host-connected hooks": hooks in settings run first, and what the host sees is the input after their rewriting |
| 2 | Native `ToolHook` and WASM `events` (`tool.before`) | Host, a host hook registered through `daemon.setHooks` | Let through, block, add words; does not rewrite input, does not approve on a person's behalf | `crates/engine/src/host_hooks.rs`: asks each in provider order, the first to block decides, and added words are merged |
| 3 | Input validation, permission check | Engine | Ask, allow, deny | `PreToolUse` is before the permission check, so it can block even under `bypassPermissions` |
| 4 | Agix `[[script]]`'s `tool.around` (QuickJS outside, Rust plugin middleware inside) | Engine | Deny, answer in its place, time limits | `agix/docs/extension_points.md`, "stacking order" |
| 5 | The tool itself, then `PostToolUse` | | | `agix/docs/ARCHITECTURE.md`: `PreToolUse` → input validation → permission → middleware → tool |

- In row 2, WASM `events` are a hook of a `ToolProvider` of the carrier, and native `ToolHook` is a hook of each extension's provider; the two are in the same slot. **Their relative order is set by the providers' assembly order; where `packages` sits in the assembly is not set by library code, so no fixed order is given here**; if you depend on the order, do not let the two handle the same thing.
- When a hook fails: a native panic and a WASM failure both count as letting through (`on_error: allow`).
- Row 4's `tool.around` is after permission: a call stopped by permission or by rows 1 and 2 never reaches it.
- Host function calls (`PluginCall`) go through this pipeline too, and `tool.around` sees `via: "host"`; `PromptGate` is on another path (before a person's words enter a turn, §6.1).

## 7. Sessions

### 7.1 Two kinds of caller, one set of semantics

The interface (a client) and your extension (the server) can both drive sessions, with queueing, interruption, settlement and broadcast exactly the same. A headless session still appears in the session list of the
space it belongs to, and the interface can attach and watch at any time.

```rust
let s = cx.sessions().create(
    SessionSpec::new()
        .space("watchlist")
        .instance("helm-research")        // omitted: the space's default instance (main if the space declares none)
        .scene("research")
        .project_root(root)
        .provider("anthropic")
        .model(&model)
        .permission_mode("default"),
).await?;

cx.sessions().send(&s, "Summarize today's moves", OnBusy::Queue).await?;

let mut tap = cx.sessions().tap(&s).await?;
while let Some(item) = tap.next().await {
    match item {
        TapEvent::Frame(frame) => handle(frame),          // the same frame a client receives: {method, params}
        TapEvent::Lagged { last_seq } => {                // you read too slowly
            let attached = tap.catch_up().await?;         // recover what is still in the buffer
            // the part already in the transcript is read with engine.session.history, by attached["history_total"]
        }
    }
}
```

- **What to do with a message when the session is busy** is decided by `OnBusy`: queue (the default), reject, interrupt this turn and run again, or feed it into the turn already running (steer). It is the same set as a person's choice in the input box.
- **A tap can fall behind**: it is a bounded channel, and the hub will not stall the session waiting for you. When you fall behind you first receive `Lagged`, then `catch_up()`: the same path a client refreshing the page takes,
  so an extension needs no separate catch-up logic.
- **To know only how a turn ended**, use `tap.next_settled()`: it waits only for `harnix.turn_settled`, loses nothing even if you fall behind, and needs no `catch_up`. The result has the stop reason, usage,
  the answer text and the tools called; read the full text with `engine.session.history`.
- Sends during an instance's reconnect go into a queue and run as usual after the instance returns and the session resyncs. A session's full name is `(instance, session)`, and the instance is carried everywhere.
- **Claiming a space**: a handle returned by `cx.sessions().in_space(space)` claims that space on every call through it; it is required when using a space-owned instance (§6.2).
  The space a session is built in is the space it belongs to forever.
- **Exposing to another space**: a session you built can be opened by another space's interface — `cx.sessions().expose(&s, "sessions", Exposure::interactive()).await?`
  (`harnix.session.expose`; `Exposure::view()` is view only). A call claiming that space can attach and read history, and with `interactive` can also send, answer questions, interrupt, roll back and rate; closing, deleting, forking, renaming, changing model, permission mode and prompt
  can still be done only from its own space. Ownership, instance and initiator do not change; a row in a list carries `exposed_to`, and in that space's list it carries `exposed_from`;
  it survives a restart, `unexpose` takes it back, and it is gone when the session is deleted. Only the extension that built it can expose it, a device cannot; the target cannot be its own space, a closed space or a `cross_space()` space
  ([concept and architecture](concept_and_architecture.md) §5.4, point 6). The flow extension exposes a task's main session this way to a space listed by the projects space (`shown_in` of `flow.start`, §23).

The details of each method, the values of `OnBusy`, attachments, capacity and settlement frames are in §17.6.

### 7.2 Writing cards into the conversation: extension entries

```rust
cx.sessions().append_entry(&s, Entry::new("alert", json!({ "symbol": "NVDA" }))).await?;
let mine = cx.sessions().entries(&s).await?;   // those this extension has written, earliest first
```

An entry goes into the session log (`harnix.session.entries.append`) and is visible across refresh, replay and a whole-session fork; **it is for people only,
not for the model**. The hub fixes the namespace to **your extension id**: an extension cannot write another's, and a device can write none (what a person says
goes through `harnix.session.send`). People viewing this session at the time of writing receive it immediately.

On the frontend it is a block with `kind: "custom"` and `type: "entry"`, whose `data` is `{ id, ns, event, payload, at }`
(`at` is the number of messages before it). Claim yours with `flow.block`:

```tsx
r.register('flow.block', {
  id: 'watchlist.alert',
  match: (b) => b.kind === 'custom' && b.type === 'entry' && b.data?.ns === 'watchlist' && b.data.event === 'alert',
  render: (b) => <AlertCard entry={b.data} />,
}, 'watchlist');
```

An entry nobody claims is not drawn.

### 7.3 Feedback on answers

When a person gives a turn's answer a thumbs-up or thumbs-down in the conversation (optionally a category and a one-line note), it is an entry recorded by the hub, not any extension's:

```text
harnix.session.feedback {instance?, session_id, space?, turn_id, call_id?, rating: "up" | "down" | null, category?, note?}
  → {feedback, entry}
entry harnix.feedback / rating, payload {turn_id, call_id?, rating, category?, note?, at, by}
```

- **Called by devices only** (`Access::device()`, `RowScope::Session`): it is a person's judgment, like changing the model; whether the caller can see the session is checked against the space it claims.
  Extensions do not rate on a person's behalf.
- `category` is one of `inaccurate`, `unhelpful`, `unsafe`, `slow`, `other`; `note` is at most 4000 characters, trimmed of leading and trailing whitespace, and an empty one is not recorded. `rating: null` is a withdrawal,
  in which case category and note are not recorded. `at` is a millisecond timestamp, and `by` is `device:<id>`.
- **Both changing and withdrawing are recording another entry**: the last one for the same turn (and the same `call_id`) stands, and earlier ones stay in the log. There is one way to read it: Rust's
  `harnix_contract::wire::current_feedback`, and the interface's `@harnix/core` `standingFeedback`.
- It is an entry, so as with §7.2: it is in the log, and survives refresh, replay and whole-session fork, and the model cannot see it; export includes it (the three formats of `harnix-app.sessions.export`, see
  [Harnix app](harnix-app.md) §2). A device viewing this session receives it immediately through `extension_entry`, and the interface updates its buttons accordingly.
- `turn_id` is the `turn_id` of this turn's frames, transcript messages and the calls in the recording; `call_id` is left for callers who rate only one call, the hub does not interpret it, and the buttons in the conversation do not carry it.
  When a trajectory marks feedback on calls: within a session, the last call of the turn with the same `turn_id` that is not a sub-agent's is the answer being rated; one with a `call_id` is marked on the call the caller pointed at.

**Privacy: not uploaded by default.** Harnix only records feedback in the local session log and sends it nowhere. For each one recorded, the hub pushes once on the topic `harnix.feedback` (no parameters)
`{instance, session_id, space, entry_id, feedback}` (the whole value is the latest one), and **only a native extension granted the kernel capability `feedback.read` can subscribe**; a device never can;
nobody has that capability in the standard assembly. An application that wants to collect feedback (aggregate it, send it to its own service) writes an extension itself, grants it `feedback.read` in the assembly, and says clearly in its disclosure where it goes;
whether to send and what to send is the application's decision. The topic is only a notification; for anything missed the session log is authoritative (`engine.session.entries {namespaces: ["harnix.feedback"]}`).

## 8. The frontend part (C)

> C is what an extension looks like in the workbench, landing on [contribution points](contribution_points.md): a native extension writes a UI package compiled into the shell (this chapter); an extension package writes iframe surfaces and declarative inline points, and a trusted publisher can also bring modules into the page ([extension packages](harnix-ext-package.md) §6). The interface is in §22.

### 8.1 Packages

| Package | Do you use it |
|---|---|
| `@harnix/react` | **Yes.** Contribution registration, `useHost()`, i18n, tokens, icons, conversation components |
| `@harnix/core` | Generally not directly; use its `/state` and `/client` when writing logic that does not depend on React |
| `@harnix/shell` | Do not import. It is the shell core, and the build script wires your `register()` into it |
| `@harnix/testkit` | Use it when writing tests |

Your space's interface package depends only on `@harnix/react` (and React itself). Each first-party extension has its own UI package (`@harnix/harnix-app`, `@harnix/observability`…),
compiled into the shell by the build and activated according to the extensions enabled in `harnix.hello`; your interface entry is ordered after them and is always called.

### 8.2 Registering a space

**A space is three columns, all three can be customized, and together they make a space**:

| Part | Field | If not written |
|---|---|---|
| Middle of the left column | `sidebar` | This space's session list |
| Centre | `center.mode`: `chat` (the default conversation, enough for most scenes), `minimized` (`overview()` + a one-line question), `hidden` (only `overview()`, no conversation) | `chat` |
| Right column | `details.tabs`: an array, or a function that varies with the selected item | Only the detail page |

What does not vary with the space is only the shell's fixed parts: the mark at the top, new conversation, search, and the avatar at the bottom (the entrance to settings; the outer ring shows the connection).
Harnix's own spaces — home, sessions, projects (and the flow space when the flow extension is linked) — are all use cases, and your product decides which to keep by
which extensions it lists; Harnix itself stays thin, and the product surface is all your spaces.

```tsx
// ui/src/index.tsx — wired into the shell at build time by virtual:harnix-modules (examples/hello-app is the complete example)
import type { HostApi, Registry } from '@harnix/react';
import { QuotesTab } from './QuotesTab';
import { Summary } from './Summary';

export function register(r: Registry, host: HostApi) {
  r.register('space', {
    id: 'watchlist',
    icon: 'globe',                              // a name in the shell's icon set
    title: () => host.t('watchlist.title'),     // copy goes through i18n, not hard-coded
    order: 20,
    center: { mode: 'chat' },                   // chat | minimized (overview + ask one line) | hidden (overview only)
    details: { tabs: [{ id: 'quotes', title: () => host.t('watchlist.tab.quotes'), render: () => <QuotesTab /> }] },
    conversation: {
      subtitle: () => host.t('watchlist.subtitle'),
      suggestions: () => [{ label: "Today's moves" }, { label: 'Give me a weekly report' }],
      notice: () => 'The Agent only proposes; placing an order needs a person to confirm',
    },
  }, 'watchlist');
  r.register('home.card', { id: 'watchlist.summary', title: () => 'Watchlist', render: () => <Summary /> }, 'watchlist');
}
```

An entry can carry `export const extension = "watchlist"`: which backend extension this interface belongs to. If written, the shell calls its `register` only when that extension is enabled,
and when the extension is disabled its registrations are withdrawn in one batch by owner; if not written (the application's own entry) it is always called.

The backend declares in the extension the same space's session policy (if not declared the default is: the `main` instance, the instance's default scene):

```rust
r.space(SpaceDecl::new("watchlist").instance("template:helm.research").scene("research"));
```

The space a session is built in is the space it belongs to forever (ledger `kernel/spaces.json`, read and written by the hub). Two interface spaces can list the same backend space's
sessions: the projects space is another way of listing a session space written with `sessions: 'sessions'`. The shell carries the foreground space on every session call,
and the hub checks it and answers `SPACE_MISMATCH` on a mismatch. To use another space's session, pick it with `@session:` in the input box: what is sent is a copy of
what it said; to have another space open your session directly, your extension exposes it there (§7.1, §17.6). The kernel knows no space id: `home`, `sessions`, `projects` and `flow` are each declared by their own extension.

Build: the template's `scripts/build.sh` wires `spaces/*/ui/src/index.tsx` in automatically; how to build by hand and which packages get deduped is in §22.5.

`space` is only one of thirteen kernel contribution points: the other twelve add things to the tool row, the conversation stream, the right column's detail, the right column's tabs, the left column's groups, the command menu, settings, session actions, shortcuts, the centre's views, and code that runs along with the open session,
and your extension can also define points of its own (`<your id>.<name>`). The shape of each point is in §22.3 and [contribution points](contribution_points.md).

### 8.3 `useHost()`

```tsx
import { useEffect, useState } from 'react';
import { useHost } from '@harnix/react';

export function QuotesTab() {
  const host = useHost();
  const [groups, setGroups] = useState<Group[]>([]);

  useEffect(() => host.subscribe('watchlist.groups', undefined, setGroups), [host]);

  const ask = async (g: Group) => {
    const s = await host.session.create({ title: g.name });   // automatically bound to the foreground space
    host.session.open(s);
    host.composer.insert(`Analyze the instruments in ${g.name}`, { session: s });   // into s's input box, inserted only once it is attached
  };
  ...
}
```

All members are in §22.4.

**You cannot get hold of Harnix's own connection**, so the same code runs under any topology. `call` lets through only the methods listed in `harnix.reachable`;
what a person at the interface cannot call, your component cannot call either. **There is no global "current session"**: each
space remembers its own current session, and `session.current()` always gets the foreground space's.

### 8.4 The conversation component

The centre's conversation is drawn by the shell, and you generally need not draw it yourself. To put a conversation in your own tab (for example a workstation's transcript), use
`@harnix/react`'s `ChatPanel` and pass `(instance, session)`. Product-specific things (voice, quick replies…) are wrapped in your application,
not added to `ChatPanel`.

### 8.5 Rules

The interface rules serve two aims: your parts must not break when the theme or language changes (so colors use only tokens and copy only keys, and static checks block violations); and the page's CSP is relaxed for nobody
(so no `eval`, remote imports, CDN, inline scripts or styles). Tests find elements by `data-testid` and `data-state`. The clauses are in §22.5.

### 8.6 Look and feel: brand, colors, copy

An application can have its own look without forking `ui/`: the name, icon and program directory are written in the profile's `[brand]` (§18); colors, copy and icons are given in the interface entry:

```tsx
// in your interface entry's register()
r.tokens({ '--accent': '#2f6fb3', '--accent-soft': 'rgba(47,111,179,.12)', '--accent-line': 'rgba(47,111,179,.4)' }, 'hello-app');
r.strings('en', { 'hello-app.greeter': 'Greeter' }, 'hello-app');
r.strings('zh-CN', { 'hello-app.greeter': '问候' }, 'hello-app');
// afterwards host.t('hello-app.greeter')
```

Tokens override only names the theme already has, so your colors still hold in the dark theme and on every part of the shell; no colors are invented. Icons are drawn on the shell's grid and stroke, so they look like one set.
What each of the three accepts and rejects is in §22.4.1; `examples/hello-app` is the complete example.

## 9. Which channel to use between frontend and backend

| Need | Use |
|---|---|
| One question, one answer | `call('<id>.x')` |
| State updates | A host topic, whole-value snapshots |
| Long-task progress | The method returns a task id, and progress is pushed to the parameterized topic `<id>.job { job_id }` |
| Large files | The bulk side channel (`cx.bulk().grant(..)` gives a one-time upload credential, `harnix.bulk.upload`) |
| Your own streaming protocol, or the HTTP shape a third-party library needs | The own link `/ext/<id>/` (no `seq` catch-up, you handle disconnects yourself) |

If one of the first four will do, do not use the fifth.

When it is not a page but the application's own Rust program (a command line, an integration test, a desktop shell) that must connect to a running process: use `harnix-client` (§27),
which has the handshake, `/rpc`, the event stream and the startup link, links no server, and compiles in the protocol version.

## 10. Common practices

### 10.1 Approval cards: this action must be nodded through by a person

The engine's permissions govern "can this tool run"; "does this business action need a person's confirmation" is yours. It can be done with the public contract alone,
and the greeter in `examples/hello-app` is a working example (it changes no Harnix crate; it is also an example of all three parts: B in `app/`, A in `agent/` — the command `greet` and the function `phrase` (called by `greeter.phrase`), C in `ui/`):

1. **Request**: when your code is about to do that thing, build a ticket (id, session, title, state, deadline) and store it in your extension.
   In the example it is `greeter.request_approval`.
2. **Record**: `append_entry(&session, Entry::new("approval", json!(ticket)))`, and the card goes onto the timeline (§7.2).
3. **Push**: the parameterized topic `<id>.approvals { instance, session_id }` pushes the current state of all of this session's tickets.
   The card subscribes to it, so several devices see the same state.
4. **Answer**: the method `<id>.approve { ticket, decision }`, **`Access::device()` — open to devices only**: the engine,
   other extensions, even your own extension cannot call it (the example's `answer_for_a_person` demonstrates this refusal). **Do not write `.with_extensions()`**:
   that would let extensions answer for a person. A ticket's state moves from "pending" only once; the first answer counts and later answers are refused.
5. **Timeout**: start a task when the ticket is built, and if at the deadline it is still "pending" treat it as a refusal, with `by` recorded as `timeout`.
6. **Audit**: write one more extension entry `approval_decided` for each decision: which ticket, the result, who (`Call::device()`).
7. **Draw the card**: `flow.block` claims entries with `ns === "<id>"` and `event === "approval"`, and the buttons call `approve`.

Tickets are in memory and gone when the process restarts; to survive a restart, write them into your extension's data directory (`ExtensionContext::data_dir()`).

**Know what it cannot prevent**: "devices only" blocks the engine, extensions and the kernel from answering for a person, but not installed third-party interfaces
(a trusted publisher's in-page modules are on a par with the page; other extension packages' iframes are also narrowed by the server to the consented `calls` and cannot reach this row).
A trading-type product should set `[ui] runtime_modules = false` in the profile.

### 10.2 Long-task progress

The method `<id>.start_job` returns a `job_id`; progress is pushed to `<id>.job { job_id }`, each time the complete state
(progress, stage, result or error). The interface subscribes to the topic. To leave a card in the conversation on completion, write an extension entry.

**Push an initial state once before handing out the `job_id`**: a topic is a whole-value snapshot, so however late the subscription, it gets the current value first and so misses
nothing at the start. `count_to` in `examples/hello-app` is written this way: its progress bar subscribes to `greeter.job`, and when done it writes a `job_done` into
the session that started it, drawn as a card by `flow.block`.

### 10.3 A space that needs an Agent of its own

See §6.2. Use an in-process template for native tools, and a daemon template for fully independent configuration; write
`.instance("template:<id>")` in the space declaration.

### 10.4 Opening MCP to external Agents

Harnix provides no MCP server or role tokens.
Until it does: start **your own listener** (a separate port) in your extension's `start()`, or hang one of your own routes, and resolve with your own tokens.
It is outside Harnix's authorization, audit and guarantees, and security is yours.

## 11. Building, versions, upgrading

- `scripts/build.sh`: `pnpm build` → `cargo build`. A plain `cargo build` without interface artifacts fails explicitly;
  `--headless` can do without the interface.
- `<app> --version` prints the application, Harnix, engine, extension API, contribution-point API and protocol versions (paste it into an issue when troubleshooting).
- **One pin**: `harnix/` pins one Harnix tag (`Harnix-v<x.y.z>-<date><number>`), and what it brings is pinned with it, so the engine's version is never something you choose. `check-pins` checks that the pin is genuine
  (what each script checks is in §25).
- **Upgrading Harnix**: bump the `harnix/` submodule → `git submodule update --init --recursive` → `sync-app-deps` →
  `check-pins`, `check-lock` → run tests. The extension interface and wire protocol only add between version bumps (§16), so raising z should not break you; for versions that bumped the number, the migration notes say what to change.
- **Migrating from 0.4.2 and earlier**: see §14; each version's breaking changes are in the Breaking section of [CHANGELOG.md](../CHANGELOG.md).
- **Shared changes**: branch directly in your `harnix/` submodule → push back to Harnix → merge and tag → you bump the submodule.
  No long-lived patches: the submodule pointer may point only to a commit that exists upstream.
- **Desktop shell**: copy `harnix/templates/desktop`, change the name and icon, and package your binary as a sidecar. In local mode
  the shell starts your application, lets the window in with the startup link, and stops it when the window closes; in remote mode the window opens an `https://` Harnix. All business traffic
  is the page's own HTTP/WS, and the shell adds no IPC (`check-no-ipc.mjs` checks); the one exception is that on macOS without a title bar the page asks to drag the window.
  See its README for details.

## 12. Testing

- Functional tests run against the **real binary**: the API layer (no browser) and the Playwright layer, both starting processes with `@harnix/testkit`.
- Models by default go through recording replay (deterministic, offline, free); `--live` connects to a real model and can write back recordings.
- Each suite has its own HOME, data root and port, so they do not cross.
- Cases carry the tags `@feature:<feature>` and `@layer:api|ui`, and the coverage table is generated from the tags.
- The application's own vitest component tests: a `link:`ed `@harnix/react` resolves `react` from the `harnix/` side, so the test has two copies of React and hooks error.
  Write `resolve: { dedupe: ["react", "react-dom"] }` in the application's vitest configuration — the same thing as Vite's dedupe in the shell build, in the opposite direction.
- Finish with `await backend.dispose()` (waits for the process to exit before deleting the directory), not `stop()`.
- On the Rust side: `harnix::testing` (feature `testing`, **unstable**) can start a process without a listener (`testing::Kernel`: the real router and hub, the engine through replay),
  or list the route table without starting a process (`testing::describe`).
- The testkit's exports are in §24; how to run, how to record and how to read the coverage table are in [testing](testing.md).

```ts
import { test, expect } from '@harnix/testkit';

test('watchlist list @feature:watchlist @layer:api', async ({ api }) => {
  const groups = await api.call('watchlist.list', {});
  expect(groups).toEqual([]);
});
```

## 13. Security: what downstream development should know

| Constraint | Is it a security boundary | What you should note |
|---|---|---|
| Methods and routes are denied by default and let through by `Access` | Yes | Think through who each method is for: `device()` is for people only, and only `with_extensions()` lets other extensions call |
| Capabilities are granted explicitly at assembly | Yes | An extra privilege is an invisible privilege, so a grant must be in `requires` / `optional` |
| The interface can build instances only from `ui` templates | Yes | Do not make dangerous parameters template parameters |
| `SPACE_MISMATCH` (refuse when a session and space do not match) | **No**, it only guards against bugs | Do not treat it as permission: any same-page code can claim any space; the real boundaries are `engine.inspect`, `engine.control`, `instances.admin` |
| "Devices only" | Holds only for the backend | It cannot stop a trusted publisher's in-page modules; see §10.1 |
| A native extension is trusted by origin | — | What your extension can do is what this process can do; do not make third-party code a native extension, make it an extension package ([extension packages](harnix-ext-package.md)), which is in the WASM sandbox and acts by the consented capabilities |
| Observability (`observability`) | If it is not linked or `[extensions] off`, its methods are withdrawn with it | It reads recordings and sessions' context and can see the complete system prompt; only for sessions of the space the device claims |
| `cross_space()` | **No**, it only guards against bugs | Among first-party only the development-time `devtools` declares it; if your own debugging surface must cross spaces, the authority is in the `engine.inspect`, `engine.control` granted to it |
| Secrets | — | Write only references in the profile, and values go through `Credentials` (§17.5) |
| The environment of commands the engine runs (`Bash`, `Monitor`, command hooks, MCP stdio servers) | **No**, it withholds only what the engine recognizes | By default (`sandbox.env.mode: inherit`) the engine inherits the product process's environment and withholds only `ANTHROPIC_*`, `AGIX_DAEMON_TOKEN` and variables named in settings (a provider's `api_key_env`, those the MCP configuration reads); the `HARNIX_CREDENTIAL_*` that the default `Credentials` reads is not among them, and the model's `Bash` can read it. Agix 0.4.6's `sandbox.env` has only `inherit` / `allowlist` and `allow`, no list that denies by name or prefix, and an embedder has no entry for registering "this variable is a secret", so Harnix does not withhold it for you. To withhold: swap in a `Credentials` that does not read the environment (keychain, vault), or write `sandbox.env.mode: "allowlist"` in the instance's settings (give the shell only the variables it needs, the rest named through `allow`). A provider's key is not in the environment but in the product's secret store (§17.3) |

## 14. Migrating existing code

### 14.0 How to do the migration analysis

When analyzing in your own repository, the inputs are: this document (especially §26's gap table) and the runnable
example `examples/hello-app`. **The code currently in your repository is authoritative**; if it does not match, go by the code.

Go through item by item, each landing as "keep / rewrite / delete / wait for Harnix":

1. **Backend**: each domain service → an `Extension`; HTTP/WS interfaces → `r.method(..)` / `r.topic(..)`, and where you really need your own protocol
   → `r.route(..)`; background tasks → start them in `start()` and push state through topics; configuration → `[ext.<id>]`, secrets → `CredentialRef`.
2. **Agent side**: native tools and scenes → `r.engine()` or an in-process template; anything that needs isolation → a spawn template; headless sessions, tap,
   `OnBusy` → `cx.sessions()` (a tap must handle `Lagged`).
3. **Interface**: each product surface → a space (`register()`); cards in a page → entries + `flow.block`;
   special drawing of tool results → `tool.row`; details → `details.panel`; settings pages → `settings.section`. Vue / hand-written
   components are all rewritten in React, with component-local state or zustand (your own dependency) for state.
4. **Data and directories**: where existing data is and where it goes now (§5.4); whether you need to write `migrate`.
5. **Tests**: switch to `@harnix/testkit` (API layer + Playwright layer), cases tagged `@feature` / `@layer`;
   recordings go in the application's own directory.
6. **Gaps**: for capabilities you use that are in §26, mark what you are waiting for, or how to prop it up in the application for now.
7. **Candidates to push back to Harnix**: ones both applications wrote, of the same shape, that cannot be built on the public contract; list them (§2).

The suggested order: change the layout and backend first, then the interface (spaces, brand), then tests, then the desktop shell, and clean up last.

### 14.1 General steps

1. Change the layout: keep only the one submodule `harnix/` (`git submodule update --init --recursive`); the workspace takes `harnix/crates/*`, `harnix/crates/ext/*` and `harnix/crates/carrier/*`;
   `sync-app-deps`, `check-pins`. Engine types in code are taken from `harnix::engine` instead (§6.1).
2. Turn the backend into extensions: one `Extension` per space's backend; move domain methods into `r.method(..)` in `register`; grants are written in `main.rs`.
3. Turn the frontend into React packages: one `ui/` package per space, registered with `register()`.
4. Switch tests to `@harnix/testkit`.
5. Delete vendored copies and copy-pasted code, get `check-pins` to pass, and have no patches.

What to change for each version that requires work from the application is written in the Breaking section of [CHANGELOG.md](../CHANGELOG.md).

---

# Part two: the interface reference

Part two (§15 and above: version numbers, the `harnix` crate, profile, command line and environment variables, directories, wire protocol, frontend, gaps) is in the [Chinese edition](harnix-ext.md#第二部分接口清单) only.
