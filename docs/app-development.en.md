# Building applications on Harnix: three modes

[中文](app-development.md)

> All three modes are implemented. **The default is mode 2**, and Harnix's own binary uses it; mode 3 is opt-in, for security-sensitive scenarios.
>
> Terms follow the [glossary](glossary.md) (Chinese): an "application" (应用) is a product built on Harnix; whatever registers methods, themes, spaces, UI or tools into a product is called an **extension** (扩展);
> one written in Rust and compiled into the binary is a **native extension** (原生扩展), and an installed `.hxext` is an **extension package** (扩展包). An Agix package is an **Agix plugin** (Agix 插件), which can be part of an extension package.
>
> This is the overview. How to write a native extension is in [Native extensions](harnix-ext.md); how to write an extension package (shared by modes 2 and 3) is in [Extension packages](harnix-ext-package.md);
> why it has this shape is in [Concept and architecture](concept_and_architecture.md) §2.2 and §4; the Harnix app that ships with Harnix (home, sessions, projects), the flow space and diagnostics are in [Harnix app](harnix-app.md).

## 0. In one sentence

**Every application is written in Rust.** Mode 1 is a pure Rust application; mode 2 adds extension packages running inside the product process (**the default**);
mode 3 runs each extension package in its own process inside an operating-system sandbox, for security-sensitive scenarios (**opt-in, not the default**).

Harnix itself is a **framework plus first-party extensions**: the Harnix app (home, session space, project space), settings, Agix plugins, observability, devices, usage accounting, flows, schedules and developer tools are all native extensions written against the framework's public extension interface;
so is `packages`, which manages extension packages. The binary Harnix ships, `harnix`, is all the first-party extensions plus `packages` and two carriers; when the profile names no carrier it runs mode 2 —
it is itself a mode 2 application.

### Three parts x three modes

An extension is one identity (for grants and audit) with at most three parts, in any combination: **A, the Agent part** (an Agix plugin; a native extension also has a Rust layer), **B, the backend part** (business logic, data, interop with Harnix and Agix), and
**C, the frontend part** (contributions to the workbench). The three modes change only where B runs and, in mode 3, where the package's own Agix runs; A and C are written the same way in all three modes.
There is one direction only: Harnix calls Agix, and an Agix plugin never calls Harnix (no host JS library, no callbacks). The definition of a part is in the [glossary](glossary.md); how to write each part is in [Native extensions](harnix-ext.md) (A §6, B §5, C §8) and [Extension packages](harnix-ext-package.md) (B §4, A §5, C §6).

| Part | Mode 1: pure Rust | Mode 2: same process (default) | Mode 3: one process per extension |
|---|---|---|---|
| **A Agent** | The native extension's Rust layer: `SceneLayer`, `Tool`/`ToolProvider`, `ToolHook`, `PromptGate` (when host state must be read), inside the product's engine; `EngineContribution::agent_package` carries an Agix plugin (the host's bundled plugin), also inside the product's engine | Same as mode 1; the package's `agent/` is installed into the product instances listed in `install_into`, sharing that instance's Agix with the product's other sessions, and now applies to every session of that instance (narrowing by space etc. is harnixai/Agix#100) | Native extensions as in mode 1; the package's `agent/` is installed into **its own process's Agix** and sees only the sessions of its own space; the product's Rust layer (`PromptGate`, tool hooks, scene layers) does not enter its engine |
| **B Backend** | Native `Extension` + `Registrar`, in the product process; no extension packages, no carrier | Same as mode 1, plus a WASM component (WIT `harnix:ext@3.2.0`): carrier `harnix-carrier-inproc`, one VM per package, in the product process | Same as mode 1, plus the same WASM component: carrier `harnix-carrier-proc` (product side) + `harnix-pkg-proc` (the extension process's entry point), in a sandboxed `ext-proc`; the product only routes |
| **C Frontend** | UI packages compiled into the shell | Same as mode 1, plus the package's iframe surfaces and declarative inline points; a trusted publisher may also ship ES modules that run in the page | Same as mode 2, with an identical frontend; its session content is rendered by the shell as untrusted content |
| Who can write it | The product owner | Same as mode 1, plus extension package authors (third parties too) | Same as mode 2, the same package |

B provides Agent tools and event hooks and does not touch the prompt (the prompt belongs to A); B calls the `[[function]]`s of its own A part through `call-function` and listens to the turns of its own space through `[events]`.

### Adding something: which interface to use

One row per thing, columns by part. Native extensions are written the same way in all three modes; extension packages exist only in modes 2 and 3; Agix plugins (installed on their own, or as an extension's A part) work in all three modes.
In the "Native" column, `r` is the `Registrar` in `register` and `cx` is the `ExtensionContext` that `start` receives; "✗" means this kind cannot write it, so use a native extension.
In "Where covered", ext is [Native extensions](harnix-ext.md), pkg is [Extension packages](harnix-ext-package.md), and harnix-app is [Harnix app](harnix-app.md).

| To add | Part | Native extension | Extension package (modes 2 / 3) | Agix plugin | Where covered |
|---|---|---|---|---|---|
| A tool the model can call | A / B | `Tool`, `ToolProvider`: `r.engine().provider(..)`; for every in-process instance: `r.engine_everywhere()` | `[[tool]]` + the component's `tools` (stateful ones, or ones needing `net` or `secret`, go here) | `[[mcp]]` (external process); `[[command]]` via `RunExt` | ext §6.1, §6.4; pkg §3.3 |
| Change the prompt or scene the model sees | A | `SceneLayer`: `r.engine().scene(..)` (the host records a block's origin as `harnix:<id>`) | An Agix plugin in `agent/` | `[scene]`, the `prompt.block` of `[[script]]` | ext §6.1, §6.3 |
| Skills, agent types | A | Ship an Agix plugin with the binary: `r.engine().agent_package(AgentPackage::new(..))` (only to `main`; a space's own instance gets it in `InstanceTemplate::contribute`); example: `examples/hello-app/agent/` (starter template in `templates/app`) | `skills/` in `agent/` (given per space), `[[agent]]` | `skills/`, `[[agent]]` | ext §6.3; pkg §5 |
| Intercept what people say | A | `PromptGate`: `r.engine().prompt_gate(..)` | `[events] on = ["prompt.before"]`: observe and veto only (no rewriting), limited to sessions in the package's own space; mode 2 (sessions of the `main` instance); in mode 3 the sessions are in the package's own engine, which has no such gate | ✗ (the settings-layer `UserPromptSubmit` hook belongs to the engine) | ext §6.1 |
| Intercept or add words before a tool call | A / B | `ToolHook` (`ToolProvider::hooks()`), when host state must be read | `tool.before` in `[events]` | `tool.around`, `tool.result` in `[[script]]` | ext §6.5 |
| `/commands` for people or the model | A | Same as an Agix plugin (via `agent_package`); example: hello-app's `greet` (`examples/hello-app/agent/`) | Same as an Agix plugin (`agent/`) | `[[command]]` (tool `RunExt`, `/name` in the input box) | ext §6.3, §6.4 |
| A piece of Agent-side logic the host calls by name | A, called by B | Put it in the bundled plugin; call: `engine.plugin.call` (capability `engine.functions`) | Put it in `agent/`; the backend calls: `call-function` (only into its own A part) | `[[function]]` (not in the model's tool list; an Agix plugin cannot call Harnix) | ext §6.3; pkg §4 |
| Methods, topics | B | `r.method(..)`, `r.topic(..)` | `[[method]]`, `[[topic]]` + a `backend-ext` component | ✗ | ext §5.3; pkg §3.4 |
| Own sessions, driving a turn | B | `cx.sessions()`: `create`, `send`, `tap`; `SessionSpec` | The backend's `host.call("harnix.session.create" / "harnix.session.send", ..)` (own space only, must be listed in `calls`) | ✗ | ext §7, §17.6 |
| Listen to turns, record usage | B | `cx.sessions().tap(..)` (one session); `cx.turns()` (every session's records, `sessions.observe`) | `[events] on = ["turn.started", "turn.settled"]` (own space's) | ✗ | ext §17.5; pkg §15 |
| Start a sub-agent under a session | B | `engine.session.startAgent` (`engine.control`) | ✗ | ✗ | ext §21.2 |
| Space | B + C | `r.space(SpaceDecl)` + the UI package's `space` registration point | `[[space]]` + surfaces `space`, `space.sidebar` | ✗ (cannot add a space) | ext §8.2; pkg §3.4, §6.2 |
| A space's own instance | B | `r.template(InstanceTemplate)`, `SpaceDecl::instance("template:..")` | ✗ (a mode 3 package has its own engine) | ✗ | ext §6.2 |
| Right-rail tabs, detail pages | C | Points `sidebar.tab`, `details.panel` | Surfaces `sidebar.tab`, `space.tab`, `details.panel` | UI module (`[[x-harnix-ui]]`); cannot add tabs to other spaces | ext §22.3, §22.7; pkg §6.2 |
| A section in settings | C | Point `settings.section` | Surface `settings.section` | UI module | ext §22.3; pkg §6.2 |
| Home page blocks, cards under an empty conversation | C | Points `harnix-app.home.panels` (defined by the Harnix app), `home.card` | Surfaces `harnix-app.home.panels`, `home.card` | UI module | harnix-app §10; pkg §6.2 |
| Cards in the conversation (extension entries), approval cards | B + C | `cx.sessions().append_entry(..)` + point `flow.block`; approval goes through a method with `Access::device()` | `[[inline.flow_block]]` (buttons call its own methods) | ✗ | ext §7.2, §10.1; pkg §6.5 |
| How a tool row looks | C | Point `tool.row` | `[[inline.tool_row]]` | UI module | ext §22.3; pkg §6.5 |
| Session actions, shortcuts, center-area views, code that follows a session | C | Points `session.action`, `shortcut`, `conversation.view`, `conversation.follower` | `[[inline.session_action]]`, `[[inline.shortcut]]`; surface `conversation.view` | UI module (`conversation.follower` is accepted too) | ext §22.3, §22.8, §22.10 |
| A UI module that enters the page | C | UI package compiled into the shell | `[[ui]]` (`trusted` publishers only) | `[[x-harnix-ui]]` | ext §22.6; pkg §6.6 |
| Own capabilities | B | `Manifest::defines(CapabilitySpec)` | ✗ | ✗ | ext §5.2, §17.4 |
| Own contribution points | C | Backend `r.ui().point(..)` + UI package `definePoint` | ✗ | ✗ | ext §22.3 |
| HTTP routes, inbound webhooks | B | `r.route(..)`, `r.static_dir(..)` | `[[route]]`: the backend receives it as `route:<name>`, the caller is anonymous, and the product first checks method, path and size against the manifest, with audit and disclosure; plus static files under `ui/` | ✗ | ext §5.3; pkg §3.3 |
| Schedules | B | Call `schedule.*` (requires the `schedule.manage` grant) | Persistent: write `schedule.own.*` in `calls`, which manages only what it created, landing on sessions in its own space (not tasks); there are also non-persistent timers (`set-timer`, lost on process restart) | ✗ (the model uses the engine's `CronCreate`) | harnix-app §9; pkg §3.2 |
| Flow packs | B | `Flow::builder().packs(..)` (the built-in xforge: feature `harnix/flow-bundles`); a project's own `<project>/.harnix/flows/` | ✗ | `[x-harnix-flows] dir = ".."` | ext §23 |
| Flow programs, read-only tools, checks, external approvals, processes, hook egress | B | `FlowBuilder::programs`, `tools`, `gates`, `approvals`, `exec`, `hook_transport` | ✗ | Checks and program steps: `[x-harnix-flows.gates]`, `.steps` | ext §23; `crates/flow/docs/guide.zh-CN.md` |

When unsure: Agent-side logic that must read host state can only live in the native Rust layer; if you need isolation, or third parties must be able to write it, it is an extension package; if you only change Agent behavior and need no backend, an Agix plugin is enough.

## 1. The three modes

| | Mode 1: pure Rust application | Mode 2: Rust + same-process extensions (default) | Mode 3: Rust + one process per extension (opt-in) |
|---|---|---|---|
| What it is | Write native extensions in Rust and assemble Harnix into a product; no extension packages installed | A mode 1 product that also installs extension packages: they run in the product process, one WASM VM per package | A mode 1 product that also installs extension packages: one process per package; the product binary re-executes itself with the subcommand `ext-proc`, which holds the host core, the VM and its own complete Agix, locked in an operating-system sandbox; the product only routes |
| Who writes what | The product owner writes native extensions (`Extension`, engine contributions, UI packages compiled into the shell) | Same as mode 1; extension packages are written by package authors (third parties too): a WASM component (WIT `harnix:ext`) + an Agix plugin (QuickJS, skills, agent types) + UI (iframe pages and declarative inline points) | Same as mode 2, **the same package** |
| Where a package's capabilities come from | — | Requested in the manifest; signature, disclosure, human consent, recorded in the consent record | Same as mode 2, rechecked on the product side |
| Build | Library `harnix`, no carrier feature; no wasmtime in the binary | Feature `wasm` (on by default in the `harnix` binary) | Feature `proc` (also on by default in the `harnix` binary) |
| Profile | — | `[ext.packages] carrier = "wasm"` (not needed when only it is linked, or when both are linked and nothing is written) | `[ext.packages] carrier = "process"`; the platform must be able to apply the sandbox |
| How packages are distributed | — | Store: publisher signature + store countersignature, precompiled `.cwasm` | Same as mode 2 |
| For which scenario | All features are written and reviewed by the product owner, and nobody else adds anything | Extension packages the product owner selects and that are highly trusted; saves memory, one process | Packages from many publishers of uneven trustworthiness: faults, files and tokens must be isolated |

In all three modes the product owner's native extensions are identical; the only difference is whether extension packages are installed and where they run.

Both WASM carriers are **built on top of native**: `packages` is a native extension that registers each installed package as an extension according to its manifest and consent record, with the same descriptor, the same route table and the same audit as native extensions.
So inside the kernel an extension package is just an extension, except that its trust is "consent" and what it can do is a subset of what native can ([Concept and architecture](concept_and_architecture.md) §4.5).

## 2. Mode 2 and mode 3

See "Three parts x three modes" in §0 for what the three parts look like in each mode.

- **Basically either/or, but not hard-coded.** Both carriers can be linked at once (the `harnix` binary does), and `packages` picks the carrier by the name in `[ext.packages] carrier` (when both are linked and none is written, it takes `wasm`);
  there is no per-feature branching in the skeleton or the host component code. In this version all of a product's extension packages follow the one carrier the product chose; the place for choosing a carrier per package is already reserved in the install record.
  "Where a package's Agent runs" (§10) is a property of the carrier, and authors should not depend on it.
- **Extension packages are carrier-neutral.** The same `.hxext` installs in every product, under either carrier. The store has only one kind of package, and authors write it once.
- **The default is mode 2.** Harnix's own binary is mode 2, and it is what we recommend to product owners who want to install extension packages; mode 3 is something a product deliberately chooses for security, not an upgrade path.
  `templates/app` starts with no carrier, which is mode 1; turn on a feature when you want to install extension packages.
  Create a new application with `node scripts/new-app.mjs <name> <dir>` (`--link-harnix` links `harnix/` to the current checkout, `--offline-lock` starts from Harnix's `Cargo.lock`: `tests/app-template.mjs` builds apps this way): it copies the template, renames it, writes `[brand]`, generates the dependency block, runs `check-pins` when `harnix/` is present, and otherwise prints the command to add the submodule ([Native extension guide](harnix-ext.md) §4).
  The template's workspace takes Harnix's crates as members (they must resolve against the application's dependency table), but `default-members = ["app"]`: a bare `cargo build` / `cargo test` in the application touches only the application itself, and does not build and test all of Harnix's crates with it.

## 3. Resource use

| | Mode 1 | Mode 2 | Mode 3 |
|---|---|---|---|
| Binary | No carrier: no wasmtime, a few MB smaller than one with a carrier | With carriers <= 104 MB (the cap in the `budget` layer; the `harnix` default build measures 52.9 MB): it carries wasmtime's runtime, not the compiler | Same as mode 2: **the same binary is also the extension process**, so there is no second program to distribute |
| Resident cost per extension package | — | The resident Store's linear memory: capped by the manifest's `memory_mb`, typically a few MB; the whole process shares one engine, and `.cwasm` code is mapped from the file | One process: the VM, the async runtime, and, when there is an `agent/` or `[[space]]`, its own Agix. Code pages share the same file mapping with the product. Cap <= 80 MB; measured (with its own Agix, sandbox on) 25.4 MB idle, 28.8 MB with one session open |
| Tool calls | In-process | One call Store per call, discarded after use | Sessions in its own engine are called locally in the process; sessions on a product instance go over the extension wire, one extra hop |
| Starting up and idling | — | A package with `resident = "on-demand"` unloads its backend after being idle, and the next call cold-starts it (milliseconds) | Enable-to-ready <= 4 s, measured about 44–47 ms; when idle the whole process stops, and it is started again the next time it is asked to do something, measured on-demand wake-up 31–35 ms; read-only lists are answered from the session list the product side has stored, without waking it |
| Limits and accounting | The product's own | Per VM: memory, time per call (epoch interruption), storage (kv + `/data`); a tool that keeps erroring stops only that tool, and a backend that keeps crashing is set aside | The same VM accounting inside the process; plus process-level accounting: an address-space limit on Linux, storage measured by the product at snapshot time, and it is stopped when it exceeds the limit by 10% |
| Sense of scale | — | A few to twenty-odd extension packages, tens to one or two hundred MB in total | One process per extension package, memory grows linearly with the number of packages |

## 4. Security

Who is inside which boundary, and what it can reach:

| | Mode 1 | Mode 2 | Mode 3 |
|---|---|---|---|
| Source of trust | Provenance: compiled into the binary, and the product owner is responsible for review; privilege is only the capabilities granted at assembly | Extension package: signed, countersigned by the store (store) or from a trusted publisher (trusted); unsigned runs only in developer mode. Capabilities come from a manifest a human consented to | Same as mode 2 |
| Backend code | Native Rust: kernel-level source, structural constraints only guard against mistakes | The extension package runs in a WASM sandbox: memory safe; no ambient files or network, `net` exact hosts, `env` allowlist, `fs` preopened directories, `storage` limit, each checked in the host functions | Same as mode 2, plus the process boundary and the operating-system sandbox (macOS `sandbox-exec`, Linux Landlock) |
| Calls into Harnix | Enter the route table as `ext:<id>`, judged by each row's access and the capabilities it was granted | The extension package enters the same route table as `ext:<id>`, reaching only the consented `calls` and its own names, narrowed further to its own space and sessions; refusals are audited | Same as mode 2; calls enter the product through the extension wire, the metadata is only a hint, and the product re-signs the call id and recomputes the call chain |
| Agent part (QuickJS, skills) | Native, trusted | **Weak point**: the package's Agix plugin is installed into the product's instance, QuickJS runs inside the instance's shared Agix and can see the events of that instance's other sessions; its trust comes from the signature, not from a sandbox | Runs in the extension's own Agix and sees only that extension's own sessions; **the product's engine policy (`PromptGate`, tool hooks, scene layers) does not enter its engine either** |
| UI | UI packages compiled into the shell, trusted | The package's UI goes into an isolated iframe (opaque origin, `sandbox`, CSP `connect-src 'none'`) and speaks only through the bridge; what it can call is the server-side "device's power ∩ manifest"; trusted publishers may ship modules that enter the page | Same as mode 2, with an identical frontend; its session content is rendered by the shell as untrusted content |
| Faults | The product's own | VM traps, timeouts and memory overruns are caught and stop only this package; **but** bugs in wasmtime or host functions, and problems in an Agix plugin, affect the whole product process | Affects only this extension process; the supervisor restarts it with backoff, and if it keeps crashing it is set aside |
| Files and data | The product's own | Each package has its own kv and `/data`; same process, separated by code boundaries | In the sandbox it sees only its own run directory and package: it cannot read tokens, devices, other extensions, the product engine's data or its own consent record |
| **Network and model credentials** | The product's own | `net` is judged on the product side, a boundary for WASM | **Not stopped**: the network is open inside the sandbox, so a compromised process can connect directly to any host, including other services on loopback; its engine uses the provider the product wrote for it (only the settings page's one; `ANTHROPIC_*` in the product's environment does not enter), and the model credentials are in its hands |

**In one sentence**: mode 2's isolation rests on the WASM sandbox, the route table, consent and signatures; it stops "a package exceeding its authority" but not "a host bug", and does not isolate the Agent part;
mode 3 adds the process boundary and the operating-system sandbox, isolating faults, resources and files, and the Agent part is its own too — **but it does not isolate the network, and does not hide the model credentials**.

In mode 3, **the process sandbox is the only boundary**: its own Agix's shell tool inherits the same sandbox, and Agix's own command sandbox is turned off inside (macOS does not allow nested sandboxes);
the cost is that the model's commands can rewrite this extension's own engine settings (permissions included), but cannot get out of the process sandbox. With `[ext.packages] sandbox = "off"` (for development only) there is no process sandbox, and Agix's own command sandbox stays on.
The item-by-item table and the reasons are in [Concept and architecture](concept_and_architecture.md) §6.6.

## 5. Target market

| Mode | For whom | Typical scenarios | Why this mode |
|---|---|---|---|
| **Mode 1** | Product teams that write all functionality themselves | Domain products and internal tools with fixed functionality that are not opened to extension by others | No carrier, so the smallest binary and no wasmtime; only source you have reviewed yourself is in the process |
| **Mode 2** (default) | Teams building vertical products (ISVs, internal enterprise platforms); individual and team users; integrators of devices and edge | Domain products (such as IPDrun, Grabix) carrying a set of extension packages chosen and reviewed by the product owner, or their own store; a general-purpose Agent workbench (Harnix itself); industrial PCs, edge boxes, all-in-one machines and display terminals, offline sites, single-tenant | Domain capability needs native Rust; with packages curated and highly trusted, in-process is the cheapest and easiest to collaborate in; when memory and disk are tight and the budget is often a single process, the risk of weak isolation is acceptable |
| **Mode 3** (opt-in) | Security-sensitive products: those facing an open store, and the third-party developers writing packages for it | Desktops or servers with ample resources, with packages from many publishers | Sources vary, one extension crashing must not take down the product, and files and tokens must be isolated; network and model credentials still depend on the publisher's trust and review |

Cloud multi-tenancy is not in this system: one process serves one user ([Concept and architecture](concept_and_architecture.md) §1.1).

## 6. How to choose

- **Building a product**:
  - Write domain capability as native extensions; if you do not let others add things to it, stay at mode 1.
  - To let others add things to the product: if you select the packages and need to save resources, use mode 2 (the default); if you face an open store and need to isolate faults and files, use mode 3.
  - Which carrier to link at build time and which to choose in the profile; the mode 3 platform must be able to apply the sandbox (macOS, or Linux with Landlock), and if it cannot, it refuses to start the process.
- **Writing extension packages**:
  - You write just one extension package, and need not care which product or carrier hosts it, except for the table in §10.
  - Needing native code, engine contributions (scenes, prompt gates), instance templates or arbitrary HTTP handlers is not something an extension package should do: ask the product owner to make it a native extension, or file an issue with Harnix.
- **Native code lives only in the product's own native extensions.** In modes 2 and 3 an extension package has only WASM and QuickJS.
  - Mode 3 has processes, which might seem to allow native binaries, but they are not allowed: a package that had one could not run in mode 2, and signing, review and cross-platform support would need a separate scheme.

## 7. Native extensions: all three modes start here

The interfaces are in [Native extensions](harnix-ext.md) and [Contribution points](contribution_points.md). The key points:

- An application repository is its own crate plus a `harnix` dependency, assembled with `App::builder()`. What can be assembled:
  - Native extensions (trait `Extension`): methods, themes, spaces, HTTP routes, tools, UI declarations, data migrations;
  - Engine contributions: scene layers, native tools, `ToolProvider`s, tool hooks and `PromptGate` for the `main` instance and every in-process instance;
  - Instance templates: give a space its own instance;
  - Your own capabilities and contribution points;
  - First-party extensions: the whole `harnix::first_party::standard()` set (including the usage accounting `metrics`), or pick a few; developer tools go in separately through `.devtools(harnix::first_party::devtools())` (below); two optional ones can be added: flows (`standard_with_flow(..)`, feature `flow`: flows, tasks in projects, a project's own flows, [Native extensions](harnix-ext.md) §23),
    and schedules (`.with(Schedules::new(), SCHEDULE_GRANTS)`, feature `schedule`: at the due time, send a turn to a session, create a session, or start a task, [Harnix app](harnix-app.md) §9);
  - The frontend UI packages, brand and profile.
- **Brand with your own name, including the directory in the project and the engine's self-name.** For an application whose profile writes `[brand] product_id`, state is in `~/.<product_id>/`,
  the project data directory is `<project>/.<product_id>/` (the engine's project layer and the project's own flows `flows/` are both here), the flow artifact directory is `<project>/<product_id>/`, and the engine calls itself `[brand] name`
  (what the model sees, the request User-Agent, the worktree branch prefix, the start of a flow run's commit `<product_name> run`); `harnix` itself still uses `.harnix` and Harnix. Both names can also be written separately in `[brand]`
  (`project_dir`, `product_name`); if they do not satisfy the engine's rules it will not start, and the error says which key to write ([Native extensions](harnix-ext.md) §18). `product_name` is the engine's `product`;
  the engine's own name (the global name in plugin scripts, `AgixError`) stays the engine's default `agix` and does not change with the brand, so plugins written for Agix work unchanged. Extensions read
  both names from `cx.product()` and do not hard-code `.harnix`. The engine that a mode 3 extension process carries still uses `.harnix` and Harnix in this version.
- **Trust by provenance, privilege by grant.** Extensions compiled into the binary are all trusted source, but the privilege they have is only the capabilities written down in `main.rs`; granting too few, too many, or something undefined all refuse to start.
  First-party extensions are the same: there is no "built-in" privilege.
- To install extension packages, turn on feature `wasm` (mode 2) or `proc` (mode 3), link `packages` and grant it `extensions.manage` (`harnix::first_party::standard_with(packages())` together with its grants); configure the profile's `[ext.packages]` as in [Extension packages](harnix-ext-package.md).
- A product can give its own store a different public key and address (`[ext.packages] store`, trusted publishers), or have no store and install local files with `installFile` only (signed ones are still verified, unsigned ones only in developer mode).
- **See what the profile resolved to: `<app> dev profile [--profile p]`.** Offline, it starts no process and does not touch the state directory: it reads the profile file, overlays the command-line flags
  (`--port`, `--scene`, `--model`, `--launch-link`, `--ui-dir` written before `dev`, as when starting the server), and prints section by section: `from` (`file`: the file wrote this section,
  `product default`: the `[engine]` the product gives when no profile is named, `default`: nothing was written), `flags` (the flags laid over this section), and `value` (the resolved value).
  String values whose key looks like a secret (`key`, `token`, `secret`, `password`) are printed as `<redacted>`, while ones like `*_env` and `*_file` that only say where the secret is are printed as is.
  The "why" of engine settings (the settings layers) is not here but in the settings page's `config.explain`.
- **Developer tools: a development profile writes `[dev] devtools = true`.** The product links in the `devtools` extension (feature `devtools`,
  `App::builder()….devtools(harnix::first_party::devtools())`, which `harnix` itself does), and it registers only when the profile has this line:
  without it (no release profile has it) it is entirely absent: no methods, no space, no rows in the route table, and the UI package `@harnix/devtools` is not activated.
  `harnix --dev` is equivalent to `[dev] devtools = true` plus `[ext.packages] dev = true` in the profile (developer tools registered, the extension packages' developer mode on), and prints a notice line at startup; the other keys of `[ext.packages]` in the profile are untouched. The second half is handed to the assembly layer by the product binary with `AppBuilder::dev_flag("packages", "dev")`, and the assembly layer itself knows no extension; your own product can likewise attach a flag to its own extension. `dev profile` prints the `[dev]` section, and the lines `--dev` adds are in the `ext` section. It is granted `engine.inspect`, `engine.functions`, `sessions.observe`, `recordings.rerun`, and the space `devtools` is cross-space
  (`cross_space`), at the bottom of the left rail, below which are four surfaces and the sessions of all spaces:
  - **Raw frames**: the selected session's frames, exactly as the hub sent them to the client (`devtools.frames`: the first read opens a tap and keeps the latest 2000 frames, with a cursor `after`
    to continue reading, filtered by `turn_id`; at most 8 sessions watched at once, `devtools.unwatch` releases one);
  - **Agix plugins**: the `[[function]]`s of plugins in the engine (`devtools.functions`), called once with a typed input (`devtools.call`, in the extension's name via
    `engine.plugin.call`, recorded in the timeline; with neither a session nor a directory it runs in the extension's own data directory; no extra permission rule), beside which is what the engine says about the selected session
    (`devtools.session`: scripts, plugin health, spent so far, and its tasks);
  - **Re-run a call**: a call recorded in the selected session (read through observability: `observability.trace` lists, `observability.trace.call` fetches the full text),
    replace or drop system blocks, delete messages, optionally choose another provider and model, then send it to the real provider (`devtools.rerun {instance?, session_id, index,
    generation?, edits?, provider?, model?}`, in the extension's name via the engine's `engine.session.rerunCall`, requires `recordings.rerun`, recorded in the timeline),
    and view the new answer side by side with the recorded one: text, tool calls (position by position), stop reason, usage. It writes no recording, changes no session and does not count toward the session's cost, but it costs provider money;
    if the recording was rewritten (`generation` does not match) it is refused, so read again and resend. "Edit and resend" in the trace inspector brings that call straight here;
    replay is still a decision for the whole process, and this path does not open it up;
  - **Turn log**: the records the hub makes at the end of each turn and when each task completes (`devtools.turns`, keeping the latest 500, with a cursor; the topic `devtools.turns` pushes the latest 50 on every new entry).

  All of it is in memory only and is gone when the process stops. Frames contain what the session said, and a re-run sends the whole system prompt out, so it is only for people developing, and does not go into a release profile;
  `recordings.rerun` is likewise held only by it.

## 8. Extension packages: the writing shared by both carriers

In [Extension packages](harnix-ext-package.md): every section of the package and manifest (including `[[tool]]`), WIT and host functions, the Agent part, UI (surfaces, bridge, `@harnix/ext-sdk`, `@harnix/ext-kit`, inline points),
trust levels, signatures, the store and consent, the `harnix-pack` tool, testing, and their interface lists. These are exactly the same under both carriers; the only differences an author can observe are in §10.
The development loop is `harnix-pack dev <package dir> --url <address>`: on a change it builds and packs, and swaps it into the running Harnix with `[ext.packages] dev = true` using `packages.installFile {replace: true}` ([Extension packages](harnix-ext-package.md) §0, §10).

## 9. The runtime of the two carriers

### 9.1 Mode 2: same process

This section is the detail of the B and A rows of the §0 table.

- **VM**: one WASM VM per extension package, only in the main process, sharing one engine.
- **The package's Agent**: the Agix plugin is installed into the product instances listed in `install_into`. Sub-agents share that instance's Agix with the product's other sessions and are separated only by context;
  its sessions are bound by the product's engine policy.
- **Tools**: one `ToolProvider` of the carrier enters every session through every in-process instance; a spawned daemon starts no VM, and the main process serves these tools on the daemon's socket and executes them in the main process. That way the package's state exists only once.
- **Idle hibernation**: an extension package with `[backend] resident = "on-demand"` unloads its backend when all of the following hold, and the next call cold-starts it (`init` reruns, state comes back from kv):
  - no subscriptions;
  - no timers;
  - no queued deliveries (topic values, timer firings);
  - no calls in flight: method calls, tool calls and event hooks all count;
  - idle for `idle_secs` (default 600 seconds, 60–86400).

  A tool call runs in its own call Store and does not wake the backend unless it `host.call`s the backend.

### 9.2 Mode 3: structure

This section is the detail of the B and A rows of the §0 table: B is in `ext-proc`, and the package's A is in its own Agix.

```
Frontend (shell + the package's iframe) ──Harnix protocol──▶ product process (routing, hub, admission, supervision, consent)
                                                  │  one inherited socketpair per extension package:
                                                  │  fd 3 extension wire (harnix-ext-wire@1) · fd 4 engine wire (Agix daemon protocol)
                                                  ▼
                                   <product> ext-proc (one per extension package, in a sandbox)
                                   ├─ host core (the same one as mode 2)
                                   ├─ harnix-pkg-vm (the same one)
                                   └─ its own Agix: installs its Agix plugins and tools; the product adopts it as instance proc.<id>
```

### 9.3 The product's duties: routing and side-channel management

- **Routing**:
  - The frontend's calls and subscriptions to `<id>.*` are rows in the route table, and the handler forwards them to the extension process over the extension wire.
  - When the extension process calls `harnix.*` it goes the other way, with the principal `ext:<id>`, and both judgment and audit are done in the product; the call id, parent call, call chain and deadline it sends are only hints, re-signed and recomputed by the product.
  - **Sessions in its space** land on its own engine `proc.<id>`, but are still held by the product's hub: it subscribes first, assigns `seq`, and manages the queue; the frontend speaks only to the product.
    The hub guards against this engine according to "extension trust": it does not forward its engine events (its turn start and end are sent separately as `harnix.host_event` according to what the hub itself read, tagged `trust: "extension"`),
    limits its frames (token bucket: 200 frames per second, burst 2000; frames that end a turn are not dropped), truncates the titles and states it reports, and nobody can call its `engine.config.*` or `engine.plugin.*`.
  - **Who can reach its engine**: calls that name `proc.<id>` (create a session, move a session, `engine.*` passthrough) are open only to this extension itself (including its iframe), its space, and cross-space calls (the space with `cross_space()`),
    and all others get `SPACE_MISMATCH`, decided before waking it. Sessions its engine creates itself (a sub-agent's) follow the parent session's space, or its space if there is no parent session.
- **Side-channel management** (not on the data path):
  - Install, signature verification, disclosure and consent: the same code as mode 2 (`packages`).
  - Registration: the product assembles the descriptor from the consent record itself and registers it itself; what the process reports is only checked for "⊆" and digest comparison, and if they differ it is killed.
  - Starting and supervision: create the socketpair, bind the principal, apply the sandbox, fork + exec this binary; readiness, health checks, backoff restart, setting aside, idle reclaim and wake-up.
  - Provider: write `main`'s provider into the settings at its engine root and push on change; this is the only source from which its engine gets a model (the process's environment is cleared).
    While the process sandbox is on, the same settings turn off Agix's own command sandbox (§4).
  - Secrets: hand it only the values of the `env` names that were consented to.
  - Egress: `net` is judged on the product side, and HTTP requests are sent by the product on its behalf over the extension wire.
  - "Extension package health" in Settings → Diagnostics: state, calls, refusals, the last few lines of the process's stderr.
- The product does not run the extension package's code, nor its Agent.

### 9.4 The extension process, the extension wire and failures

- **`ext-proc` is a subcommand of the product binary**:
  - There is no second program. The facade registers this subcommand for the product under feature `proc`, without changing one line of the product's `main.rs`; `[ext.packages] proc_program` can point to a separately built, leaner binary.
  - The subcommand is dispatched before reading the profile, taking the state lock or assembling any extension: it does not read the profile and does not touch the state directory.
  - At startup it receives: the inherited fds, the package directory and the run directory; the environment is cleared, and `HOME`, `TMPDIR` and the working directory are all under the run directory.
  - The first frame reports its version, the Agix version it links, and the VM engine's fingerprint; it is let through only when all three equal the product's, verbatim.
- **The extension wire**: NDJSON JSON-RPC 2.0 over inherited streams, bidirectional; the methods the process sends are `proc.*`, and the product's are `ctl.*`. **There is no listening socket**: there is nothing for another process to connect to, and
  identity is the child process that received fd 3 when it was started. **Same-machine only**: paths on the port are passed as paths (the unpacked package and the run directory are read by the process itself), so both sides must be on the same machine.
- **The call chain goes over the wire with the call**: a call issued by the host core takes the inbound call it is serving as its parent call; when the backend calls itself back through the product, the chain the product computes already contains this extension,
  and the host core in the process refuses it on the spot (`EXTENSION_UNAVAILABLE{reentrant}`) instead of waiting for a timeout to replace the backend. Cancellation is part of the call (`$/cancel`), and deadlines are enforced at the receiver too.
- **When the extension process crashes**:
  - Its methods answer `EXTENSION_UNAVAILABLE{starting}` (backing off) or `{faulted}` (set aside); `proc.<id>` answers `INSTANCE_UNAVAILABLE`.
  - The product does not withdraw its rows, and frontend subscriptions do not jitter with the process restart; its sessions come back through Agix's persistence, and resync after reconnecting.
  - Three crashes within 60 seconds of starting set it aside; disabling and re-enabling starts over. Fatal errors the process finds itself (wrong inherited fd, the VM engine cannot be built, `.cwasm` hash mismatch) exit with code 78 and are not retried;
    a sandbox that cannot be applied is found by the product before starting, and the process is never started.
  - If its engine floods (exceeding the frame limit for 3 consecutive seconds): the product kills this extension process, counted as a crash however long it has been running; `proc.<id>` stays and is listed as degraded, and reconnects on the next run.
- **When the product restarts**: the extension process exits when its stdin breaks; after the product comes up it restarts and re-registers it from the install records.

### 9.5 What this version does not have

- **Choosing a carrier per package**: a product's extension packages all follow the one carrier the product chose.
- **Cross-machine extension processes, process pools and pre-warming**: the wire is NDJSON over a stream, and swapping in another stream does not change the protocol, but this version is local-only and starts on demand.
- **Network cut-off and a model relay for extension processes**: the network is open and the model credentials are in its engine (§4). Egress is already judged only on the product side, and the provider is just a field handed to the process, so adding these two changes neither the wire nor the package.

## 10. What an author can observe between the two carriers

**A package is carrier-neutral — except for the points below.** [Extension packages](harnix-ext-package.md) lists the same table:

| | Mode 2 (same process, default) | Mode 3 (process) |
|---|---|---|
| Where `agent/` is installed | The product instances listed in `install_into` | The Agix in its own process |
| Where its space's sessions run | The product's instance (the manifest's `instance`, default `main`) | Its own engine `proc.<id>` |
| The product's engine policy (`PromptGate`, tool hooks, native tools, scene layers) | **Takes effect** | **Does not take effect** (deliberate: its Agent is its own) |
| The product instances in `install_into` | Install the agent package, sessions use its tools directly; tools go to all in-process instances | Tools likewise go to all in-process instances (over the wire); `install_into` is only validated at install time |
| `fs:project` | Available | **Not available**: the project is outside the sandbox; there is no `/project` in tool calls, and the disclosure says so. Tools that depend on it (such as showcase's `read_project`) cannot read the project in mode 3 |
| The project directory of its own sessions | The product's project | Only under its `run/work/` |
| Its session content in the shell | Trusted content | Untrusted content: HTML is shown only as text, links become text, images allow only `data:` |
| `[[x-harnix-ui]]` and `[x-harnix-flows]` in `agent/` | Take effect | **Do not take effect**: the former is a module that enters the page, and the latter's flow directory is on the product side |
| The reach of `[[script]]` | All sessions of the instance | Only its own sessions |
| `events` when the process is not running | Judged every time (the hook runs in a temporary Store) | A process reclaimed when idle is woken first, one restarting after backoff is waited for, and if it cannot start within 30 s this call is refused; no judgment when the package is stopped |
| Tool call deadline | The component's `timeout_ms` | Same (both carriers share one implementation) |
| Crashes, resources, files | Affect the whole product; VM accounting | Affect only it; process accounting; sandbox (§4) |
| Latency | In-process | One extra hop each time |

Everything else is exactly the same: manifest, WIT, host functions, UI, bridge, signatures, store, consent. Authors need keep only one rule: **do not depend on the differences between the two carriers**. For example, do not assume your own sessions and the product's other sessions are in the same Agix,
and do not assume the product's prompt gate or tool hooks will block anything for you.

**What each carrier can do** (an extension package is a subset of native; the reasons are in [Concept and architecture](concept_and_architecture.md) §4.5):

| | Native | WASM same-process | WASM process |
|---|---|---|---|
| Methods, topics, spaces, tool specs, iframe surfaces, inline points | ✔ | ✔ (manifest) | ✔ (manifest) |
| UI packages compiled into the shell | ✔ | ✗ | ✗ |
| ES modules that enter the page | ✔ | `trusted` only (`ui.page`) | `trusted` only |
| Tool implementation | `Tool`, `ToolProvider` | The component's `tools`, via the carrier's `ToolProvider` | Same, called locally in its own engine; calls for product instances go over the wire |
| Tool hooks | ✔ | ✔ (`events`: observe and veto) | ✔ (in its own engine; over the wire on product instances) |
| Scene layers, `PromptGate` | ✔ | ✗ | ✗ (its own engine uses its own scene) |
| Instance templates | ✔ | ✗ | ✗ (its engine is adopted, not a template) |
| Arbitrary HTTP handlers | ✔ | ✗ (`static_dir`) | ✗ |
| Define contribution points, define capabilities, `cross_space()` | ✔ | ✗ | ✗ |
| Capabilities | The native items of the kernel catalog and extension declarations, granted at assembly | package items, via consent | Same, rechecked on the product side |
| Scope | Per `Access` | Limited to its own space and sessions | Same |

## 11. Shared code and layering

| Layer | Crates | What it handles | Mode 1 | Mode 2 | Mode 3 |
|---|---|---|---|---|---|
| Skeleton | `harnix-contract`, `harnix-kernel`, `harnix-authz`, `harnix-router`, `harnix-transport`, `harnix-hub`, `harnix-instance`, `harnix-engine-api`, `harnix-engine-link`, `harnix-engine`, `harnix-supervise`, `harnix-host`, `harnix-assembly` | Protocol, internal interfaces, admission, route table, transport, hub, instance registry, engine vocabulary (half of the extension's S1, half of the skeleton's S3), the Agix seam, child-process supervision, extension host, assembly | ✔ | ✔ | ✔ (product side) |
| Extension interface | `harnix-ext`; facade `harnix` | The extension interface (S1); `harnix::ext`, `harnix::engine`, `App`, `first_party`, `carriers` | ✔ | ✔ | ✔ |
| First-party extensions | `harnix-ext-{harnix-app,settings,plugins,observability,devices,metrics,flow,schedule,devtools}` | One native extension each, depending only on `harnix-ext` (`settings` also depends on `harnix-host-api` during a transition, see harnix-ext.md §17.8; `flow` also depends on the flow library) | ✔ | ✔ | ✔ |
| Flow library | `harnix-flow` | Flow definitions, run records, kernel, dispatcher, storage and flow packs; sessions only through the trait `SessionHost`. It depends on no Harnix crate and not on Agix, and the whole directory can be copied away (guarded by `crates/flow/tests/deps.rs` and `scripts/check-flow-copy.sh`) | ✔ | ✔ | ✔ |
| Host component interface | `harnix-host-api` | Runtime registration, starting extension processes, adoption (S3, by `extensions.manage`) | | ✔ | ✔ |
| Extension package management | `harnix-ext-packages` | Install records and consent, the store, upgrade and rollback, choosing a carrier by name, registering a package as an extension | | ✔ | ✔ |
| Carriers | `harnix-carrier-inproc` · `harnix-carrier-proc` | The mode 2 carrier · the product side of the mode 3 carrier (starting, rechecking, the product end of the extension wire, adoption of `proc.<id>`) | | ✔ · | · ✔ |
| Shared by carriers | `harnix-carrier-shared` | What the two carriers share: the roster of running packages, UI entries, how a package's tools look in a session, the `ui` route of `/ext/<id>/` | | ✔ | ✔ |
| Distribution and trust | `harnix-pkg` | The manifest `harnix-ext.toml`, the package `.hxext`, signatures, the store and downloads, disclosure, egress policy; the packing tool `harnix-pack` | | ✔ | ✔ |
| Port and wire | `harnix-pkg-port` | What the host core needs done outside (`Kernel`: the product's; `Agent`: the engine's) and what the outside needs it to do (`Control`), each call carrying `CallMeta`; feature `socket` is the extension wire over a stream | | ✔ | ✔ |
| Host core | `harnix-pkg-host` | Lifecycle, registry, health, dispatch, progress, hibernation | | ✔ | ✔ (extension process side) |
| VM | `harnix-pkg-vm` | wasmtime's engine, Store, health, accounting, hibernation; feature `compile` brings Cranelift | | ✔ | ✔ (extension process side) |
| Extension process entry point | `harnix-pkg-proc` (library) | The one the `ext-proc` subcommand runs: host core + VM + wire client + its own Agix; the sandbox is applied by the product at exec | | | ✔ |
| Frontend | Shell core, first-party UI packages, bridge, `@harnix/ext-sdk`, `@harnix/ext-kit`, inline points | | ✔ | ✔ | ✔ (identical) |

The feature chain: the library `harnix` defaults to no carrier, and the application chooses; `harnix-cli` defaults to `wasm`, `proc`, `flow`, `schedule`, `devtools`, `otel` (both carriers linked; with no `carrier` written it takes `wasm`). `flow` links in `harnix-ext-flow` and its library `harnix-flow`, `schedule` links in `harnix-ext-schedule`, `devtools` links in `harnix-ext-devtools` (registered only with `[dev] devtools = true`); `otel` gives the engine OTLP export: the library `harnix` does not enable it by default, and the official binary `harnix-cli` does (it sends only when `telemetry.otlp_endpoint` is set). `wasm` links in `harnix-ext-packages` and `harnix-carrier-inproc`;
`proc` links in `harnix-ext-packages`, `harnix-carrier-proc` and `harnix-pkg-proc`, and registers the subcommand `ext-proc`. In a build with neither on, none of these crates is linked, and there is no wasmtime in the binary.

- **Compiler**: product builds do not carry Cranelift. `harnix-pkg`'s `compile` pulls in `harnix-pkg-vm/compile`, for the packing tool `harnix-pack` and tests only.
- **HTTP egress**: an extension package's HTTP requests are judged on the product side by `net` and sent by the product; mode 3 hands them to the product over the extension wire (`proc.fetch`).

These boundaries are guarded by `crates/harnix/tests/layering.rs`:

- The three layers distribution and trust, port, and host core do not depend on the skeleton's internals (kernel, router, hub, instance, authz, transport, host, assembly), the extension interface, HTTP frameworks, wasmtime, or any Agix crate;
  `harnix-pkg`'s dependency on `harnix-pkg-vm` must be optional, and `harnix-pkg-port`'s external dependencies go no further than async-trait, serde and serde_json (tokio only under `socket`).
- Only `harnix-pkg-vm` links wasmtime; it depends on no Harnix crate itself and not on Agix. `harnix-pkg-vm` is depended on only by the host core, the extension process entry point and `harnix-pkg` (optionally);
  the host core is depended on only by the mode 2 carrier and the extension process entry point.
- `harnix-ext-packages` depends on no carrier or VM; the product side of the mode 3 carrier links neither the VM nor the host core, nor the extension process entry point; the extension process entry point links neither the skeleton's internals nor the extension interface.
- `harnix-carrier-shared` is depended on only by the two carriers, and itself depends on neither carrier, the extension process entry point, the VM, the host core nor `harnix-engine`; the two carriers do not depend on each other.
- Only `harnix-engine` depends on Agix; first-party extensions depend only on `harnix-ext`, and host components may also depend on `harnix-host-api`; `harnix-host-api` is depended on only by assembly and host components.
- The skeleton, the extension interface and the host component code have no branches that choose a carrier by feature; only the facade and `harnix-cli` may.
- The port is run across a wire (the same code on a `UnixStream::pair`: every method round trip, cancellation, deadlines, forged metadata corrected, backpressure, an oversize frame disconnects), proving the two carriers are one set of semantics.
