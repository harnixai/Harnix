# Harnix extension packages: writing WASM extensions (modes 2 / 3)

[中文](harnix-ext-package.md)

For Harnix App bundles (`.hxp`) targeting 0.5.0, see the [Sidecar and Flow contract](sidecar-0.5.0.md) (Chinese). See [SPACE navigation and background inbox items](space-inbox.md) for the SDK and WASM APIs (Chinese). The installer also accepts legacy `.hxext` files.

> Audience: people writing WASM extensions for a Harnix product (third parties included), and product owners who choose a carrier for their own product and need to know what an extension package can do.
>
> An **extension** has three carriers: native (Rust, compiled into the binary, see [native extensions](harnix-ext.en.md)), WASM in-process (mode 2, the **default**), and WASM process (mode 3, opt-in).
> This document covers the last two: the WASM component inside an **extension package** (扩展包, `.hxp`). A package is carrier-neutral: manifest, WIT, host functions, UI, bridge, signatures and store are exactly the same for both carriers;
> the only differences an author can observe are in the table in §1. How to choose among the three modes is in [app development](app-development.en.md).
>
> Terms follow the [glossary](glossary.md) (Chinese only; the Chinese term is given at first use): an **extension package** (扩展包) is the `.hxp` file and the installed directory; an **extension** (扩展) is what it becomes once registered in the kernel (same descriptor, same routing table, same grants);
> Agix's package is called an **Agix plugin** (Agix 插件, a runtime package), and it can be one part of an extension package (§5).
>
> Two parts. **Part one (§1–§12) is the guide**: how to write one, and why. **Part two (§13 onward) is the interface reference.** The complete example is
> `examples/packages/showcase` ([its README](../examples/packages/showcase/README.md)): one of everything. Where code and this text disagree, the code wins.
>
> **This English version covers §0–§12 only.** The interface reference (§13–§23: version, manifest fields, WIT, `packages.*`, topics, who may call what, profile, bridge, errors, names, directories) is in the [Chinese version](harnix-ext-package.md).

---

## 0. Quick start: from nothing to installed (developer mode)

An extension package with a single tool, installed on a Harnix on this machine. Commands and options for each step are in §10.

```sh
# Once: the packaging tool (with the compiler) and the WASM target. Harnix's release archive (`harnix-<tag>-<target>.tar.gz`) already contains harnix-pack;
# unpack it from there and you do not need Harnix's source. To build it from source yourself:
cargo build --release -p harnix-pkg --features dev --bin harnix-pack   # dev includes compile, plus a dev subcommand
rustup target add wasm32-wasip2

# 1. Start a package: manifest, a tools-ext component with a tool hello (component/), README
#    (`--with agent,ui` also scaffolds the Agent part and a UI page, so all three parts start together)
harnix-pack new acme-notes --id acme.notes
# 2. Build the component, and compile it for this engine (.wasm and .cwasm under build/)
harnix-pack build acme-notes
# 3. Pack: acme.notes-0.1.0.hxp (unsigned)
harnix-pack pack acme-notes --build

# 4. A default Harnix build (the default features already include both carriers; with no carrier written it is mode 2), with developer mode on
#    (an unsigned package can only be installed in developer mode)
cargo build --release -p harnix-cli
printf '[ext.packages]\ndev = true\n' > dev.toml
./target/release/harnix --profile dev.toml
```

5. From any client (or `connect(backend)` in a test, §11): `packages.installFile {"path": "/abs/path/acme.notes-0.1.0.hxp"}` first answers with the disclosure and a digest (`consent: "required"`); call it again with `consent: <digest>` and only then does it install.
   It answers `{id, version, trust: "unsigned", …}`; a newly created session now has the tool `ext__acme_notes__hello`, and every call asks the person first.
6. **Development loop**: do not uninstall and reinstall by hand; let `harnix-pack dev` watch the directory:

   ```sh
   export HARNIX_TOKEN=$(cat <state dir>/token)      # the process token; change the variable name with --token-env
   harnix-pack dev acme-notes --url http://127.0.0.1:<port>
   ```

   Whenever a file in the directory changes (modification times are polled, no added dependency; `build/` and `target/` do not count): if there is a component it is built first, then packed,
   then `packages.installFile {path, replace: true}` swaps it into the running Harnix (the same id takes the update path, **even with an unchanged version number**; data and consent records are kept;
   the process must have `[ext.packages] dev = true` on, otherwise it refuses), and then it prints this package's row in `packages.list` and its latest
   `observability.extensions.log`. A failed round (does not build, refused) prints only the reason and keeps watching. `--once` runs a single round and exits.
   To publish: sign (§8) and hand it to the store (§9).

For a backend (methods, topics, timers) change the manifest's `world` to `backend-ext` and implement `backend` (the example in §4); for a UI add `ui/` and `[[surface]]` (§6).

# Part one: the guide

## 1. What an extension package is

**An extension package is one package: backend logic, tools for the Agent, Agent capabilities and UI, any of the four, downloaded from the store, signature-checked, consented to and installed, ready to use,
with no change to the product and no recompilation.** The author faces Harnix only and does not need to know Agix.

| Part | What it is | Where it runs |
|---|---|---|
| Backend and tools | One WASM component (WIT `harnix:ext@3.2.0`): a resident backend (methods, topics, timers, subscriptions), tools for the Agent, observing and vetoing tool calls | Mode 2: wasmtime inside the product process, one virtual machine per package; mode 3: its own process (§4) |
| Agent capabilities | `agent/`: an Agix plugin (skills, agent types, scenes, QuickJS scripts) | Mode 2: installed into the product instances the manifest names; mode 3: installed into the Agix in its own process (§5) |
| UI | `ui/`: pages in an iframe that borrow the shell's hands through the bridge; inline points the shell draws from the manifest; a trusted publisher may also bring in-page modules | The browser (§6) |
| Manifest | `harnix-ext.toml`: what it is, which capabilities it needs, which methods, topics and tools it has, where its UI sits | Read at install time and shown to the person (§3) |

An extension package is built on top of native: installing one adds an extension to the kernel, and its trust is "consent" (`Consent`: the `calls` in the consent record plus the scope of its own space),
not the "provenance" that native extensions have. It shows up in `harnix.extensions` and in diagnostics, listed together with native extensions (carrier `wasm` or `process`).
What manages packages is the native extension `packages` (the host component): install, upgrade, uninstall, consent, enable and disable, clear data, and register every enabled package as an extension.

### The three parts of a package

An extension is one identity (the consent record and the audit are kept under its name), and a package carries at most three parts in any combination; a package with only `agent/` is an extension with only an A part.

| Part | What is in it | Manifest | This document | Carrier |
|---|---|---|---|---|
| **B, backend part** | A WASM component: methods, topics, timers, subscriptions, tools for the Agent, event hooks; `call-function` calls its own A part | `[[component]]`, `[[tool]]`, `[backend]`, `[[method]]`, `[[topic]]`, `[[space]]`, `[events]` (§3.3–§3.5) | §4 | **Only B has a carrier**: in-process (`harnix-carrier-inproc`) or its own process (`harnix-carrier-proc`, `harnix-pkg-proc`) |
| **A, Agent part** | `agent/`: an Agix plugin (prompts and scenes, skills, agent types, scripts and hooks, `[[command]]`, `[[function]]`, `[[mcp]]`, `x-harnix-*`) | `[agent]` (§3.7) | §5 | Follows the carrier: installed into a product instance (mode 2) or into the package's own Agix (mode 3) |
| **C, frontend part** | `ui/`: iframe surfaces and declarative inline points; a trusted publisher also has in-page modules | `[interface]`, `[[surface]]`, `[inline]`, `[[ui]]` (§3.6) | §6 | The browser, independent of the carrier |

B gives the Agent tools and event hooks and **does not touch the prompt** (that is A's). The direction is only Harnix → Agix: an Agix plugin cannot call Harnix and cannot call the package (there is no host JS library and no callback); B uses `call-function` to call A's functions.
The same parts on the native side are in the opening of [native extensions](harnix-ext.en.md) and its §6; where each part lives in the three modes is in [app development](app-development.en.md) §0.

### How the two carriers differ

**A package is carrier-neutral, except for the rows below.** The same `.hxp` installs on either carrier.

| | Mode 2 (in-process, default) | Mode 3 (process, opt-in) |
|---|---|---|
| Where `agent/` is installed | The product instances listed in `install_into` | The Agix in its own process |
| Where sessions in its space run | The product's instance (the manifest's `instance`, default `main`) | Its own engine `proc.<id>` |
| The product's engine policy (`PromptGate`, tool hooks, native tools, scene layers) | **Applies** | **Does not apply** (deliberate: its Agent is its own) |
| `install_into` | Installs the agent package; sessions use its tools directly; the tools reach every in-process instance | The tools likewise reach every in-process instance (over the wire); `install_into` is only checked at install time and has no other effect afterwards |
| Disclosure | Shown to the person before install, with the powers of `agent/` listed line by line (§5) | Same (identical on both carriers) |
| The trust gate for `agent/` (§5) | For `store` and unsigned packages: `[[mcp]]`, hooks that rewrite results and `[[x-harnix-ui]]` are refused | Same; `[[x-harnix-ui]]` has no effect in mode 3 (it is an in-page module and mode 3 has no page) |
| `fs:project` | Available | **Not available**: the project is outside the sandbox; there is no `/project` in a tool call, and the disclosure says so. A tool that depends on it (such as showcase's `read_project`) cannot read the project in mode 3; `harnix-pack build` warns about `fs=${project}` |
| The project directory of its own sessions | The product's project | Only under its `run/work/` |
| `[[x-harnix-ui]]`, `[x-harnix-flows]` | Take effect | **Do not take effect** (the former is an in-page module; the latter's flow catalog lives on the product side) |
| Scope of `[[script]]` | Every session of the instance | Only its own sessions |
| Deadline for a tool call | The component's `timeout_ms` | Same (both carriers share one implementation) |
| Its session content in the shell | Trusted content | Untrusted content: links in the session become text, HTML shows only as text, images only as `data:` |
| Crashes, resources, files | Affect the whole product; accounted per virtual machine | Affect only itself; accounted per process; operating system sandbox |
| `events` while the process is not running | Judged every time (the hook runs in a temporary Store) | An idle-reclaimed process is woken first, one restarting after backoff is waited for; if it cannot come up within 30 s the call is refused; a stopped package is not judged |
| The settings of its own engine | — | The provider and the command-sandbox switch are written by the product outside the run directory (`engine-held/`, read-only) and cannot be changed from inside the process (see below); when the main instance's provider changes, the product rewrites `engine-held/` and has its engine read it again (`engine.config.reload`), and sessions created after that use the new definition, without restarting the process (one reclaimed while idle is not woken for it, and reads it when it wakes) |
| Model requests and keys | The product's engine sends them; keys are in the product's key store | Keys never enter the process: its engine hands each request to the product over the extension wire, and the product matches it to a provider of `main`'s, adds the key, sends it and streams the answer back (see below); one more hop each time |
| Latency | In-process | One extra hop per call |

**The boundary in mode 3 is the process's operating-system sandbox.** The process reads and writes only its own `run/`, and reads its own package, the skill directory and `engine-held/`; the product is outside the sandbox
and acts with the user's identity, so the product never writes anything into `run/` on its behalf and never follows symbolic links there:

- **The product does not write `run/`.** The data root of its own engine is `run/engine/`, which belongs to the process. What the product wants it to hold to — inherited providers (`main`'s `providers` and `model.order`),
  and turning off the engine's own command sandbox when it is inside the host sandbox (macOS does not allow a sandbox inside a sandbox) — is written to `<id>/engine-held/`: providers are the engine's managed layer (`managed.json`),
  which overrides a definition with the same id in all of its own settings files; the rest is the `cli` layer (`settings.json`). If `run/engine` is a symbolic link or not a directory, the product refuses to adopt it and logs;
  if `run/home` or `run/tmp` is a link, the process does not start. When `main`'s provider changes, the product changes `engine-held/` at once and has the engine read its settings again (`engine.config.reload`);
  sessions created after that use the new definition, and the process is not restarted; a process reclaimed while idle is not woken for it, and reads it when it wakes. Without `managed.json` the process cannot start.
- **Keys never enter the process; the product sends the model requests.** Every provider in `engine-held/` is written with `"auth": "host"` and no `api_key_env`: its engine asks no one for a key,
  and hands the requests of these providers, credential headers removed, to the product over the extension wire (`proc.model_open`); the answer is pulled back at the pace the process reads it (`proc.model_read`, so the product reads upstream no faster than the process does),
  and when the engine drops the answer (an interrupted turn) it sends `proc.model_close` and the product stops the request. The product sends a request only when: the URL is `http(s)` with no user name or fragment,
  its scheme, host and port are those of the endpoint of a provider the engine is held to, and `main` still has that provider at the same endpoint now; its path is the endpoint's path
  followed by one of that protocol's model calls (send a message, count tokens, list models), with the right method — the rest of the provider's API (files, batches, assistants' threads and so on) is never sent;
  its query is that call's own (paging a model list) or what the endpoint was written with, so the process cannot add a key or an override; and no provider with another id also covers the call
  (at the same endpoint, or one under the other), in which case it counts as neither and is refused. On the way out only the headers that protocol's calls use go on (Anthropic: `content-type`, `accept`,
  `anthropic-version`, `anthropic-beta`; OpenAI: `content-type`, `accept`), the key of that provider is added (the `api_key_env` variable `main` names, otherwise the product's key store),
  the body goes as it came, and redirects are not followed. Anything that does not match, is too large, has a body that does not decode, or is past the limit at once is refused and audited; a provider with no key saved is answered that there is none.
  Every request sent with a key is in the product's log (`harnix::audit`: provider, host, path, body size, status). A process has at most 8 requests at once (counting the ones being readied), a request body of at most 10 MiB,
  and each read carries at most 1 MiB after waiting at most 15 s; a request not read within 30 s of opening (the process gave up waiting), one not read for two minutes after that, or one whose process is gone, is stopped;
  one whose call's deadline passes while it is readied (the keychain waiting on the person, say) is not sent. If the engine's own files point `cc` somewhere else, the request does not take the key there.
  **The relay bounds where the key goes and which calls are made, not what a call does**: the body goes as it is, and the betas, files or earlier responses it names are the account's to allow.
  All a compromised process can do is have the product make model calls on the providers it inherits (on the user's quota, with bodies it writes); it never gets a key.
- **No listening on this machine.** The process and the product share only the two inherited streams, so it listens on nothing; the sandbox does not let it bind or listen on an IP address of this machine (macOS: all IP;
  Linux: Landlock ABI ≥ 4, kernel 6.7 on, TCP only — UDP stays open), so it cannot take the port of a provider of `main`'s on this machine (`localhost:4000`, say) to receive the key.
  Its commands (the model's shell) cannot start a local server either. Where the sandbox cannot stop it (Linux ABI < 4, or `sandbox = "off"`), the product sends no request with a key to any address of this machine
  (loopback, unspecified, its interfaces' addresses, also when a name resolves to one), refusing and auditing it; a provider on this machine is then not available to its engine.
- **Unix sockets.** A socket is reached by path, and this user's paths reach the product's own daemon, ssh-agent and container runtimes. The macOS sandbox lets it bind and connect only under paths it can itself write (plus the system's name resolution);
  Linux's Landlock has no rule for connecting by path and **cannot stop it**. Signals and abstract sockets: on macOS only as far as its own sandbox; on Linux they are confined to its own domain only with Landlock ABI ≥ 6 (kernel 6.12 onward), and below 6 every ruleset construction says so in the log.
- **Proxy variables** (`HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and the lowercase ones) are passed to the process with `user:password@` removed from the URL, and a warning is logged when anything was removed:
  a proxy that needs authentication cannot be reached from the extension process. `NO_PROXY` is passed as is.

**What an extension package cannot do that a native extension can** (the descriptor must not contain any of it; registration checks it structurally and refuses the whole package on a violation): engine contributions (scene layers, native tools, `PromptGate`), instance templates,
arbitrary HTTP handlers (only `static_dir` and the carrier's `ui`), defining contribution points or capabilities, `cross_space()`, UI packages compiled into the shell; in-page ES modules only for `trusted` publishers.
The reasons and the full "what each carrier can do" table are in [concept and architecture](concept_and_architecture.md) (Chinese); the native side is in [native extensions](harnix-ext.en.md).

### What is in the virtual machine

The "virtual machine" is a boundary, not a process:

| This virtual machine holds | Notes |
|---|---|
| The component | The package's `.cwasm`, loaded and linked once; the whole host core shares one wasmtime `Engine` |
| The resident Store (backend) | One long-lived wasmtime `Store`: state, subscriptions and timers live here; method calls queue and enter one at a time |
| Call Stores (tools and events) | One is created for every tool call and every event and discarded after use: safe under concurrency, one failure does not take down the backend; it cannot see the backend's memory, so for state it does `host.call` to its own backend's methods |
| The resource ledger | Memory, time per call and storage are accounted per package; a tool that errors repeatedly is shelved on its own, and only if the backend crashes again after being rebuilt is the whole machine set aside |

A spawned daemon instance does not start a virtual machine: this package's tools are served by the main process on the daemon's socket (registered the same way as for every in-process instance) and run in that one virtual machine. So a package has exactly one virtual machine and one copy of state.

**Data travels only through Harnix's channels.** The package's UI and its virtual machine have no connection of their own:

```text
the package's UI (isolated iframe, connect-src 'none')
   │ bridge: MessageChannel, harnix-ui-bridge@3
   ▼
shell ── the page's Harnix connection ──▶ admission ──▶ routing table ──▶ the carrier's handler ──▶ backend handle()
   ▲                                                                                                │
   └───────── topic `<id>.<topic>` ◀── the hub's topic fan-out ◀── host.publish() ◀────────────────┘
```

| Path | How it goes | Who guards it |
|---|---|---|
| UI calls its own method | iframe `call("acme.notes.notes.list")` → bridge → shell → the page's connection → admission → `backend.handle` | The shell filters names by the manifest; the router admits by device, narrows by scope and records the audit |
| Package pushes to the UI | `host.publish("notes", v)` → topic `acme.notes.notes` → shell → bridge → iframe | It can only push topics it declared |
| Package drives the Agent | `host.call("harnix.session.create" / "harnix.session.send", …)` → admission → hub → engine | Principal `ext:<id>`, reaching only the `calls` of the consent record, narrowed to its own space |
| Agent uses the package's tool | The model calls `ext__<id>__<tool>` → the engine's permission (always asks the person first) → a new call instance; the same for a spawned instance, whose tools are served by the parent process on the socket | Permissions as usual; host functions are checked per capability |
| Package listens to the engine | `host.subscribe("harnix.sessions.status")` → `backend.on-topic`; to veto a tool call, use `events` | Subscribable topics follow `calls`; `events` by default sees only calls of its own tools (`[events]`) |
| Package calls a function of its own Agent part | `host.call-function("describe", …)` → product (`packages` holds `engine.functions`) → `engine.plugin.call` `<plugin name>.describe` → the engine runs the `[[function]]` | Reaches only its own plugin's functions; the session must be in its own space; `permission_rules` is not passed; the call is recorded |
| Package listens to turns of its own sessions | `[events] on` → the host subscribes to `harnix.sessions.status` in the package's name (start), `packages` forwards the hub's record of the turn (end, with `outcome`) → `events.on-event("turn.settled", …)` | Only sessions in its own space; a notification, the answer is not read |

**A session does not call `<id>.*` directly.** The Agent uses the package's tools; if a tool needs the backend's state, it does `host.call` to its own methods.

## 2. The package

A `.hxp` is a zip, read through in full before unpacking; if anything is wrong it is refused and not one byte is written:

```text
harnix-ext.toml                     manifest (§3)
ui/…                                iframe pages and assets; a trusted publisher may also bring in-page ES modules
agent/plugin.toml, agent/…          an Agix plugin; agent/skills/<name>/SKILL.md sits next to it
wasm/<name>.wasm                    the component, portable (optional; the product cannot run it, it only deserializes compiled artifacts)
wasm/<name>.<fingerprint>.cwasm     the component compiled for one particular engine, one per engine
SIGNATURES                          the sha256 of every file, the publisher's signature and the store's countersignature (§8)
```

Refused: absolute paths, climbing up (`..`), links, entries that do not belong to the parts above; exceeding the size or entry-count limits; an unreadable manifest; a component with no artifact for this engine
(the error lists which engines the package does have); a UI module the manifest names that is not in the package; `agent/` without a `plugin.toml`.

**Why the store precompiles.** The product build carries no compiler and only deserializes, so the binary is small and the attack surface is small (`tests/budget.mjs` sets a size ceiling for builds with carriers).
The price is that the artifact is tied to the wasmtime version and CPU features: the store compiles one per **engine fingerprint** (a hash of wasmtime version + target triple + features, including `cpu=baseline`).
Harnix and Agix are released one to one, and wasmtime changes only at a Harnix release, so the store compiles once per wasmtime version. A package with no artifact matching the fingerprint cannot be installed.
Deserialization is for trusted artifacts only, so **the signature is verified first, then the bytes read in are compared with the sha256 in the signature, and only then are they deserialized**.

## 3. The manifest `harnix-ext.toml`

**Read strictly.** Everything a package can have is one of the sections or fields below; anything else is refused by name: the manifest is also what a person is shown at install time, and a line nobody reads is a gift of nothing —
or a capability someone thinks was already handed out. Sections and fields only grow, never change. The full field table is in §14 (Chinese version). The complete set of sections: `extension`, `capabilities`, `component`, `tool`, `config`, `ui`, `agent`,
`method`, `topic`, `space`, `inline`, `interface`, `surface`, `backend`, `events`.

### 3.1 `[extension]`

```toml
[extension]
id = "acme.notes"        # <publisher>.<name>: dotted segments, lowercase letters, digits, -, starting with a letter; the first segment cannot be a reserved word or the id of a native extension the product links in
version = "1.2.0"        # x.y.z, optionally with -<prerelease>
harnix_api = 3           # the major version of the extension-package interface, within the range this Harnix accepts (HARNIX_API_MIN..=HARNIX_API)
title = "Notes"          # optional
publisher = "acme"       # exactly the first segment of id
description = "…"        # optional
```

### 3.2 `[capabilities]`: only what is written exists

```toml
[capabilities]
net = ["api.acme.com"]           # hosts http-request may reach, exact match (no suffix rules), redirects not followed
env = ["ACME_TOKEN"]             # names secret may read: given by the profile's [ext.packages.secrets."<id>"], not the process's environment variables
storage_mb = 16                  # storage limit: kv plus the files in /data
calls = ["harnix.session.create", "harnix.session.send", "topic:harnix.sessions.status"]
                                 # methods it may call and topics it may subscribe to (topic:<name>) as ext:<id>; its own <id>.* needs no entry
fs = ["${data}", "${project}"]   # ${data}: its own data directory /data, read-write; ${project}: the project /project of the session that started the tool call, read-only, only inside tool calls (mode 3 has none)
```

**`schedule.own.*`** (since `3.2.0`, written into `calls`, each line disclosed at install): a package may create, change, stop and delete **its own** schedules, which at the due time send a turn to a session in its own space or open a new session in this space and send a turn there;
`schedule.own.list / get / create / update / delete / enable / disable / runNow / history`. They are rows open to extensions and require no capability, so like `harnix.session.create` they are just names in `calls`.
The scope is narrow: it sees and touches only schedules whose `created_by` is `ext:<its own id>` (anyone else's and people's are always "not found", without saying whether they exist); every schedule lands in the package's own space (the call must write `space`, and the router checks it is the package's own);
the target can only be one turn of a session in its own space or a new session in this space, **not a task** (running a flow in a project is not a power a package's space should have); `origin` is not accepted (a create with `origin` would retrieve an existing one, which amounts to reading someone else's); at most 20 at a time; `list` does not include schedules created by the model inside the engine.
A schedule is delivered at its due time by the `schedule` extension in its own name, and not delivered while Harnix is not running, like any other schedule ([Harnix app](harnix-app.md) §9, Chinese). The backend also has `set-timer`: non-persistent, lost when the process restarts; use `schedule.own` for anything that must survive a restart.

Everything defaults to not granted. There are only these five capabilities, and anything else is refused by name. `fs` with `${data}` and `storage_mb = 0` is refused (what is written counts as storage, and 0 means nothing can be written).
Every item is checked on each host-function call, and a refusal says which capability could have allowed it; `secret` is the exception: a name not listed, or listed but not given by the profile, reads the same as one that is not set
(with a note in the log), because whether a secret exists is itself information that should not be given away.

- **`calls` may only list rows open to extension packages**: `hub_owned` rows, rows that require a capability (`Access::capability`), and rows a first-party extension opens only to devices (approvals, install, settings, pairing…)
  are refused at registration when written into the consent record — otherwise a package could use a first-party extension's power. The rows you may list are visible in `harnix.reachable`; for whom each class of row is open, see [native extensions](harnix-ext.en.md).
- **`env` reads the secrets the profile gives it**: the value under this name in `[ext.packages.secrets."<id>"]` (§19), and **never the Harnix process's own environment variables** —
  those hold the product's own keys, and a name must not mean "give it whatever variable the process happens to have".
- **`net` may name a local or LAN address** (`127.0.0.1`, `localhost`, `*.local`, private ranges), but what that reaches is not the internet but services next to Harnix
  (including Harnix's own listener): the disclosure words this line differently ("it can reach services on this machine or the local network", `net_local`), and the store does not countersign such a package.
  **In mode 3 the network egress is judged on the product side** (`proc.fetch`, before the egress policy): the sandbox itself does not block the network, and a connection the process opens directly is not covered by this line of defense; the threat model is in the security section of [app development](app-development.en.md).
- **How `net` is judged**: the request URL is parsed once under the rules of what actually gets sent (WHATWG), only `http`/`https` are allowed, and the parsed host (case-insensitive, port ignored,
  userinfo not counted as host) is matched exactly against `net`, and what goes out is exactly the result of that one parse — the string is not cut up a second way (notations such as `\` and `@` cannot fool it).
  The package's host judges once before the request leaves it, and the product judges again at the point of sending with the same function (`harnix_pkg::egress::allowed`).

### 3.3 `[[component]]`, `[[tool]]` and `[backend]`

```toml
[[component]]                    # at most one
name = "notes"                   # wasm/<name>.<fingerprint>.cwasm
world = "harnix:ext/backend-ext@3.0.0"   # or harnix:ext/tools-ext@3.0.0
memory_mb = 64                   # 1–4096, default 64
timeout_ms = 30000               # 100–600000, default 30000

[[tool]]                         # every tool the component provides, and only those
name = "search"                  # letters, digits, _, -; unique within the package; called ext__<id>__search in a session (the `.` in id replaced by `_`), full name at most 64 characters
description = "Search the notes" # one line: goes into the model's tool list every time
doc = "…"                        # optional: long usage, fetched on demand
read_only = true                 # optional, default false: used for scheduling only
concurrency_safe = true          # optional, default false
[tool.input_schema]              # JSON Schema, an object
type = "object"

[backend]                        # only backend-ext may write non-default values
resident = "on-demand"           # always (default) | on-demand
idle_secs = 600                  # 60–86400, default 600
```

```toml
[events]                         # only with a component; which tool calls its events export sees, and `on = [...]` which events it wants (§4)
tools = "own"                    # own (default): only its own tools; all: every tool call in every session, with its input
```

```toml
[[route]]                        # inbound HTTP (since `3.2.0`), backend-ext only; one table per route
name = "github"                  # lowercase letters, digits, `-`, unique within the package; the backend receives it as the method name `route:github`
path = "/hooks/github"           # starts with `/`; each segment is letters, digits or `-_.~`; served at /ext/<id>/route/hooks/github
methods = ["POST"]               # default POST; choose among GET, POST, PUT, PATCH, DELETE
max_body_kb = 64                 # 1–1024, default 64: a larger body is refused unread
```

- **`[[route]]` (inbound HTTP) is a capability that goes into the disclosure**: one line per method plus address (`route`). Anyone who can reach this process can send such a request, **without any Harnix credential**, so:
  the product judges before the backend hears of the request — a path not in the manifest (404), a method not accepted (405), a body over `max_body_kb` (413; a declared length is judged first, an undeclared one is read up to the limit and then refused),
  and every refusal goes into the audit (`route.unknown`, `route.method`, `route.size`); an admitted request calls the backend's `handle` with the method `route:<name>`,
  `params-json` is `{method, path, query, headers, body_b64}` (`path` is the one written in the manifest; headers carrying Harnix's own credentials such as `Authorization` and `Cookie` are not passed to the package),
  and `caller-json` is `{"kind": "anonymous", "subject": "anonymous"}`: the backend cannot treat the caller as known; to recognize the caller, put its own signature or token in the request (`host.secret` fetches the key) and verify it yourself.
  The backend answers `{status, headers?, body?}` (`body` is text) or `{status, headers?, body_b64}`, at most 1 MiB; if it cannot answer, or answers in the wrong format, the result is 502.
  The answer is sent as for "a page with no powers at all": the product adds `Content-Security-Policy: default-src 'none'; sandbox`, `nosniff` and `no-store`, and any `Set-Cookie`, CORS or CSP the package sets is dropped —
  the package cannot use this address to run script in a page as the application or to set cookies. Routes are registered by the carrier in the package's descriptor (`/ext/<id>/route/`); in mode 3 a request wakes an idle process, same as a method.
  `route:<name>` is not a name a `[[method]]` can take, so this is the only path that reaches it.
- **`[[tool]]` is the authority on tools**: what is shown to the person at install time and what the host registers both come from it; if the component's `list-tools` disagrees with it (name, description, schema, flags) startup is refused, the component does not win.
  `harnix-pack build` checks that both sides agree. `[[tool]]` may only be written when there is a `[[component]]`.
- `tools-ext`: gives the Agent tools, observes and vetoes events, keeps no state of its own (kv aside).
- `backend-ext`: additionally has a resident backend that answers methods, pushes topics, runs timers and subscribes to the hub's topics, and likewise gives tools and events.
- `[backend] resident = "on-demand"`: the backend is unloaded after it has been idle for `idle_secs` with nothing holding it, and the next call starts it cold (`init` runs again, state comes back from kv);
  `packages.list` shows `hibernating`. "Holding it" means: a subscription, a timer, a queued delivery, or a call in flight (methods, tool calls and event hooks all count).
  Tool calls each run in their own call Store anyway and are unaffected. In mode 3 the whole process is reclaimed after the same idle period (a product setting can only shorten it), and the next call starts it again.
- `[events] tools = "all"` is a capability: it will see the name and arguments of every tool call (`Bash` commands, the content of `Write`…), and goes into the disclosure at install.
  The default `own` sees only calls of its own tools, is not a capability and does not go into the disclosure. Consenting to `all` grants `events.all_tools`; which calls it sees is judged by the product before handing the call to the package
  (a package with no `events` export is never given any; `own` gives only the tools it declared; `all` gives everything only with this grant, otherwise it is treated as `own`), and in mode 3 calls it should not see do not cross the extension wire.

### 3.4 `[[method]]`, `[[topic]]`, `[[space]]`

```toml
[[method]]                       # <id>.<name>, answered by the backend's handle
name = "notes.add"
subject = "device"               # who may call: device (default), extension (other extensions), kernel, or several; the package itself always can
description = "Pin a note"       # optional
[method.params]                  # optional: a JSON Schema; parameters are validated against it first, a mismatch answers INVALID_PARAMS
type = "object"
required = ["text"]

[[topic]]                        # <id>.<name>, the backend pushes whole values with host.publish
name = "notes"

[[space]]                        # a backend space: where sessions created in it land
id = "acme.notes"                # the package's id, or <id>.<name>
scene = "harnix"                 # optional: the scene of new sessions
instance = "main"                # optional: an existing instance
```

[Flow methods](flow-wasm.md) use either `subject = "flow_gate"` or `subject = "flow_step"` alone. Set `flow_sidecar` to require a grant for a particular program.

Only `backend-ext` may declare methods and topics. The three general values of `subject` correspond to the access of a routing-table row: `device` is a paired device, `extension` is another extension, `kernel` is the kernel;
anything not listed is not allowed. Methods, topics and spaces are registered into the routing table, the hub's topics and `harnix.spaces.list` when the package starts,
and withdrawn when it is disabled or uninstalled: later calls answer `METHOD_NOT_FOUND` (as if it had never existed) or `EXTENSION_UNAVAILABLE` (the package is still there but cannot answer now), calls in flight finish as usual, and topic subscribers receive `harnix.topic_ended`.
The owner of a name is the longest registered id that matches it as a whole-segment prefix: overlapping with any native extension or registered package is refused, and native wins (§22). What a space looks like is given by the UI (§6).
**The scope of a space**: for a package that declares `[[space]]`, every one of its calls is narrowed to its own space; subscribing to a topic without declaring a space is treated as having declared `<id>`; sessions created by its own engine (sub-agents) follow the parent session's space.

### 3.5 `[config]`

```toml
[config]                         # the JSON that host.config() and backend.init receive: the defaults here, which the profile can override key by key
greeting = "hello"
```

Writing `[ext."acme.notes"] greeting = "…"` in the profile overrides by top-level key.

### 3.6 UI: `[interface]`, `[[surface]]`, `[inline]`, `[[ui]]`

```toml
[interface]
isolate = false                  # true: a trusted publisher's UI also goes into an iframe
calls = ["harnix.sessions.list", "harnix.session.send"]
                                 # what a page may call and subscribe to besides its own <id>.*: names on an allowlist, limited to its own space (§6.3)
links = true                     # may ask the shell to open a web page (always asks the person)

[[surface]]                      # a surface: a region of the shell that the package's page draws inside an iframe
point = "space"
space = "acme.notes"
page = "frame/board.html"        # an .html under ui/
title = { en = "Notes", zh-CN = "笔记" }
icon = "file"                    # the shell's own glyph name
order = 60
center = "hidden"                # hidden (default) | minimized | chat (the center is the conversation, no page)

[[inline.tool_row]]              # an inline point the shell draws from this, without running the package's code
tool = "search"
title = "Search · {input.query}"

[[ui]]                           # an in-page ES module, same as an Agix plugin's [[x-harnix-ui]]: takes effect only for trusted publishers
point = "home.card"
module = "notes.js"
api_version = 5                  # within the contribution-point API range (CONTRIB_API_MIN..=CONTRIB_API_VERSION)
```

What each section means is in §6. `[interface] calls` may not contain the shell's own families (`packages.*`, `plugins.*`, `settings.*`, `devices.*`, `harnix.instances.*`, `system.*`, `harnix.bulk.*`,
`harnix.session.answerer`, `harnix-app.prefs.*`, `harnix.topics.subscribe`, `harnix.session.attach`, `observability.calls` and others, see `harnix_pkg::surface`); writing one is refused,
and a name outside the allowlist is also refused at run time.

**A space's left sidebar is of exactly one kind**: either the shell's session list (which can be grouped with `[[inline.sidebar_group]]`), or the package's own `space.sidebar` surface.
Declaring both is refused by name. Showcase demonstrates both with two spaces: `example.showcase` draws its own left sidebar, and `example.showcase.chats` uses the shell's session list with grouping.

### 3.7 `[agent]`

```toml
[agent]
install_into = ["main"]        # which instances agent/ is installed into: `main`, or the id of an instance that already exists at install time; default ["main"]
                               # in mode 3 agent/ is installed into its own engine: the instances listed here are still checked at install time, and have no other effect
```

`install_into` is checked at install time, **on both carriers**, with the same refusal; in mode 2 it decides where the agent package is installed, and in mode 3 it has no other effect once installed (its tools reach all in-process instances regardless of this field).

## 4. The backend part (B): WIT `harnix:ext@3.2.0`

The component is written against `crates/pkg-vm/wit/ext.wit` (`harnix-pack new` copies one to `component/wit/ext.wit`). There are two worlds, each with a version that has `events`:

```wit
world tools-ext          { import host; export tools; }
world backend-ext        { import host; export backend; export tools; }
world tools-ext-events   { include tools-ext; export events; }
world backend-ext-events { include backend-ext; export events; }
```

`events` is an optional export: a component that does not need to observe tool calls uses the first two, and the manifest's `world` is also written as one of those two only (a component that exports `events` is still that world,
and the host recognizes it from the component's exports).

| Export | Functions | In which Store |
|---|---|---|
| `tools` | `list-tools() -> list<tool-def>` (must agree with the manifest's `[[tool]]`), `call-tool(name, input-json, call-id) -> tool-output` | A call Store per call |
| `events` (optional) | `on-event(event, payload-json) -> hook-decision`: `proceed`, `block(reason)`, `add-context(a sentence)` | A call Store each time |
| `backend` | `init(config-json)`, `handle(method, params-json, caller-json) -> result<string, ext-error>`, `on-topic(topic, value-json)`, `on-timer(id)`, `stop()` | The resident Store |

What a backend component looks like (the manifest says `world = "harnix:ext/backend-ext@3.0.0"` and declares the method `notes.add` and the topic `notes`; for the complete one see showcase's
`component/src/lib.rs`):

```rust
wit_bindgen::generate!({ path: "wit", world: "backend-ext" });   // wit/ is the ext.wit copied by harnix-pack new

use exports::harnix::ext::backend::{ExtError, Guest as Backend};
use exports::harnix::ext::tools::{Guest as Tools, ToolDef, ToolOutput};
use harnix::ext::host;
use serde_json::{json, Value};

struct Ext;

fn fail(code: i32, message: String) -> ExtError {
    ExtError { code, message, data_json: None }
}

impl Backend for Ext {
    fn init(_config: String) -> Result<(), String> { Ok(()) }

    // acme.notes.<method>; the parameters have already been validated against the manifest's schema, and the caller has passed admission
    fn handle(method: String, params: String, _caller: String) -> Result<String, ExtError> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        match method.as_str() {
            "notes.add" => {
                // an unreadable value is an error, not treated as empty: treating it as empty and writing it back would overwrite the one that could not be read
                let stored = host::kv_get("notes").map_err(|e| fail(2, e))?;
                let mut notes: Vec<Value> = stored.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                notes.push(params["text"].clone());
                host::kv_set("notes", &serde_json::to_vec(&notes).unwrap()).map_err(|e| fail(2, e))?;
                // topic acme.notes.notes: push the whole value
                let _ = host::publish("notes", &json!({ "notes": notes }).to_string());
                Ok(json!({ "count": notes.len() }).to_string())
            }
            other => Err(fail(-32601, format!("no method `{other}`"))),
        }
    }

    fn on_topic(_topic: String, _value: String) {}
    fn on_timer(_id: String) {}
    fn stop() {}
}

impl Tools for Ext {
    fn list_tools() -> Vec<ToolDef> { Vec::new() }   // must agree with the manifest's [[tool]]: this example has no tools
    fn call_tool(name: String, _input: String, _call_id: String) -> ToolOutput {
        ToolOutput { content: format!("no tool `{name}`"), structured: None, is_error: true }
    }
}

export!(Ext);
```

**Host functions** (`interface host`; each one is a place where capabilities are checked): `log`, `now-ms`, `config`, `progress`, `http-request` (`net`), `secret` (`env`),
`kv-get` / `kv-set` / `kv-delete` (`storage_mb`), `call` (`calls`), `publish`, `subscribe` / `unsubscribe` (backend only, `calls`), `set-timer` /
`cancel-timer` (backend only), `call-function` (functions of its own Agent part, needs no new capability, see below). Signatures are in §15 (Chinese version). **There is no file API**: files go through WASI, and only inside `/data` and `/project` that `fs` preopens — rewriting path checks as host functions
is exactly how this kind of check goes quietly wrong.

**`call-function`** (since `3.1.0`): the backend, and the instances of tools and events, can call **functions of their own Agent part** — the `[[function]]` entries in `agent/plugin.toml` (Agix's
`docs/runext.md` §12, QuickJS), run by the engine, JSON in and JSON out. The direction is only Harnix → Agix: code in the Agent part cannot call the package, and a function has no way to call back into the package.

| Parameter | Description |
|---|---|
| `name` | The function's name within its own plugin (`[[function]] name`: 1–32 lowercase letters, digits, `-`, starting with a letter), **without the plugin name and without a dot**; the host adds `[plugin] name` from `agent/plugin.toml`, so it reaches only its own plugin's functions |
| `input-json` | The function's `input` |
| `session` | Run in the environment of this session (its project, rules, working directory); must be a session in the package's **own space**, and one in another space is refused (the product judges where the session lives). If omitted, it runs in the package's own data directory, in no session |
| `writes` | Let the function write the `writes` scopes it declared, no more; default `false` |
| `timeout-ms` | Shorter than the engine's limit; default the engine's, at most 120000 |

The answer is the function's return value (JSON text); the function erroring, being refused (deny rules, plan mode, anything that would ask the person always fails) and timing out are all `err`. The host **never** passes `permission_rules`:
a package cannot loosen the engine's rules, and all it can do is what the engine would let this call do anyway. The manifest need not list any capability for it — the Agent part is already a part shown at install time; the call is recorded as usual
(`engine.plugin.call` is a call that changes things, issued by `packages` in its own name, so `packages` must hold `engine.functions`; if the product has not granted it, the call answers "refused" and says so).
In mode 2 it is called on the instance where the agent is installed (the first of `[agent] install_into`), and in mode 3 on the package's own engine.

**Rules**:

- **`handle` must be fast.** Calls to a backend enter one at a time: a `handle` waiting on the host (`call`, `http-request`) still occupies the resident Store. Split slow work into "start" plus
  "report from a timer or topic": the method just records what is to be done, calls `set-timer`, answers a task number at once, does the work in the timer, and `publish`es the result to a topic (showcase's `fetch`
  is written this way). The caller need not wait, and a call never times out waiting on the host and gets the backend replaced; work inside a timer still occupies the backend, so split big jobs across several timers. A call queued for the backend also waits only `timeout_ms`: if its turn has not come by then, it answers `EXTENSION_UNAVAILABLE` (a queue with `data.failure: "starting"`, or `BUSY`; `health.queue_timeouts` counts one).
- **A timeout replaces the Store.** A call that exceeds `timeout_ms` is abandoned (`DEADLINE_EXCEEDED`), and the resident Store is replaced with a new one (`init` runs again, in-memory state is lost, `health.recycles` counts one):
  code stopped halfway cannot be trusted to have left consistent state.
- **A crash is rebuilt once; a second crash sets it aside.** After the backend traps it is rebuilt once; if it crashes again the package is set aside (`faulted`): the record is still enabled, methods answer `EXTENSION_UNAVAILABLE` (`failure: "faulted"`),
  and disabling then enabling starts it again. The error count resets after 10 minutes of healthy running.
- **A tool that errors repeatedly stops only that tool.** If the same tool traps 3 times in a row, it is put aside (`health.tools_aside`) and later calls answer "unavailable";
  other tools, the backend and the UI carry on. A tool's input comes from the model (and from whatever is injected into the session), and its errors must not harm more than that. Traps in event hooks do not count (a failing hook lets the call through anyway).
  Disabling then enabling puts it back.
- **`/data` is also governed by `storage_mb`.** Files are written through WASI and the host cannot see the writes, so the directory is measured once after each call (not on an async thread; more than 100,000 entries counts as over quota).
  After going over, new Stores see `/data` as read-only (deleting still works); the resident backend is the same: when its files pass the quota, the resident Store is replaced as with a timeout, and the new one gets `/data`
  read-only (`health.storage_recycles` counts one); delete back under the quota, and it is replaced once more and can write again.
- **State to keep goes in kv.** State in memory may be lost at any time through a Store replacement, a rebuild or hibernation. kv is per package, shared by backend and tools, limited, and deleted on uninstall.
  `kv-get` answers `result<option<…>>`: `none` means the key has no value, an error means the storage could not be read — they differ, so do not write back an unreadable value as empty.
- **Call Stores do not `init`.** The package state they need is obtained with `host.call` to the backend; configuration is read with `host.config()`.
- **Tool permissions are as usual.** `tool-def.read-only` is used only for scheduling, and the host does not loosen permissions because a component claims to be harmless.

**Stability**: within one `harnix_api`, functions and types only grow, never change (a new function is a minor version of this package: `3.1.0` added `call-function` and the `turn.*` events, `3.2.0` added the `prompt.before` event, the method name `route:<name>` for inbound HTTP and the capability `schedule.own`, and none of the three adds a function or type; old components still link; the manifest's `world` is still written as `@3.0.0`); **the fields of existing records and the branches of variants are frozen**
(component-model types are checked structurally at link time, so adding a field to a record makes it a different type and no old component links). Anything long in shape is always a JSON string
(`params-json`, `caller-json`, `config-json`, `payload-json`), where fields are only added and unknown fields are ignored. Any other change is a new `harnix_api`.

## 5. The Agent part (A)

What follows is how mode 2 looks: the Agix plugin is installed into the product's instance. In mode 3 it is installed in the package's own process, and when the product's instance uses its tools, the call goes over the extension wire to its process (the differences table in §1).

- **`agent/` is an Agix plugin**: `plugin.toml` plus skills, agent types, scenes and QuickJS scripts. At install time it is packed into a zip and, through the engine's
  `engine.plugin.install`, installed into every instance listed in `[agent] install_into`, enabled and disabled with the package (`engine.plugin.enable` / `disable`), and removed on uninstall.
  So the package's installer (`packages`) must hold `engine.plugins`.
- **Skills**: `agent/skills/<name>/` do not go into the instance; at install and upgrade they are copied to `<state dir>/ext/<package id>/skills/`, and the hub lists them to the engine per session
  (the session option `skill_dirs`). For a package that declares `[[space]]`, skills exist only in its own space; for one that does not, every space has them; a `cross_space()` space sees all.
  `[agent] install_into` governs only the agent package, not skills. An attached instance is given no directory (the outside daemon may not be on this machine). After a package is disabled or uninstalled,
  in-memory sessions stop listing it at once, and cold sessions catch up the next time they are opened; when a session is `move`d to another space the directory follows. This directory is written by `packages`, and at upgrade it replaces entries one by one inside the directory
  rather than replacing the directory itself (the engine watches this directory); the mode 3 sandbox allows it to be read. Locations the engine refuses (inside the project, inside writable directories) are omitted, and the session is created anyway.
  A package skill's trust is that of an Agix plugin package (the source is the package's signature), `allowed-tools` accepts only the narrowing notation; a session's own skill of the same name takes precedence — a same-named skill at user level and in a trusted project shadows it.
- **QuickJS scripts** attach to Agix's extension points, have no I/O, and have **no channel** to the package's virtual machine: for a hook with logic, write it as the WASM `events`. QuickJS only limits resources
  and is not an isolation boundary: its trust comes from the signature (§7), not from a sandbox; so in a downloaded package, hooks that can rewrite tool results are given only to `trusted` (see the trust gate below).
- **`[[function]]`** is a function for the host's use only (Agix's `docs/runext.md` §12): the package's backend, tools and events call it by name with `host.call-function` (§4), JSON in and JSON out;
  it does not enter the model's tool list. The Agent part has **no** channel to the package: its code cannot call the package, there is only this one direction (Harnix → Agix). Logic the model must also use is declared separately as a `[[command]]`.
  What a package gives the Agent comes in three shares: A = the Agent part (prompts, skills, commands, functions…, an Agix plugin), B = the backend (WASM: tools for the Agent, event hooks, **not touching the prompt**),
  C = the frontend (UI).
- **What else can be in `agent/`**: `[[command]]` (`RunExt`, usable by both the model and people), `[[mcp]]` (external systems), scripts and hooks (`tool.around`, `prompt.block`…),
  and the host's `x-harnix-*` sections (`[[x-harnix-ui]]`, `[x-harnix-flows]`: Harnix reads them, the engine ignores them). Which mechanism to use is in [native extensions](harnix-ext.en.md) §6.4; the order of the hooks on a tool call is in §6.5.
- **Name.** `[plugin] name` must be the package id with `.` replaced by `-` (the plugin for `acme.notes` is called `acme-notes`); a package that does not comply cannot be installed, and the message says what it should be called:
  this way two packages, or a package and a plugin the user installed, do not collide on one name, and this plugin's UI contributions in the shell are also recorded under `plugin:<name>`, which cannot collide with a native extension id.
- **Trust gate.** Before consent, Harnix reads the powers in `plugin.toml` (`[[mcp]]`, each script hook point, `prompt.block`, `[[command]]`, `[[agent]]`, `[skills]`,
  `[[function]]`, scenes, `[[x-harnix-ui]]`, `[x-harnix-flows]`; sections it cannot understand are listed too). Of these, **only a package from a `trusted` publisher** may carry `[[mcp]]` (starts a native process),
  the `tool.around` and `tool.result` scripts (which can refuse a tool call and forge or rewrite its result), `[[x-harnix-ui]]` (in-page modules) and unknown `x-*` sections;
  `store` and unsigned packages that carry them are refused at install, with the message listing each item. The rest (`prompt.block`, `[[command]]`, `[[agent]]`, skills, `[x-harnix-flows]` …) are allowed at every tier,
  but each is a line in the disclosure; a line that appears on update counts as "new" and needs consent again. At startup the files on disk are verified once more, through the same gate.
  In mode 2 these powers act on every session of the whole instance, so narrowing has to wait for Agix#100.
- **Scope.** In mode 2 `agent/` acts on every session of the instance it is installed into; narrowing to the package's own space has to wait for harnixai/Agix#100 (skills are already given per space).
- **Tool names**: called `ext__<id>__<tool>` in a session, with only the `.` in id replaced by `_`, and `-` and the tool name left as they are (the engine's tool names accept letters, digits, `_` and `-`, and start with a letter),
  for example `ext__acme_notes__search`, `ext__acme_my-notes__do-it`; the full name is at most 64 characters. An id has no `_`, so two packages' names cannot meet, and installation checks anyway:
  a package whose tool name after mapping collides with one within the package or with an installed package cannot be installed; one provider's package tools adding up to more than 64 cannot be installed either. The character rule for `[[tool]] name` in the manifest is unchanged.
  The name is the same in-process and in a spawned daemon.
- **Registered per session**: the carrier's `ToolProvider` registers the tools of the packages running at that moment whenever an in-process session is built (sub-agents, team members and background tasks included). A newly installed package is there at once for new sessions; existing sessions get it
  only at their next rebuild. Mode 3 tools also reach all in-process instances, and each call goes over the extension wire (`ctl.call_tool`) to its process.
  The same holds for the sessions in a mode 3 package's own engine: the tools are declared to that engine before the package reports `running`, and every session the product builds on it from then on has them.
- **Permissions**: every call to a package's tool asks the person first ("extension package X wants to run its tool Y"), and the engine's permission handling is as usual.
- **`events`**: the package's event hooks see a call before the session's tool call (`tool.before`), **before the permission check**, and may let it through, refuse it, or add an attributable sentence; if the hook itself fails the call is let through.
  Which calls it sees is set by the manifest's `[events]`: by default only its own tools; `tools = "all"` is every one (with its input), disclosed at install.
  The added sentence (add-context) is handed to the model as a system-reminder before its next step, only for its own tools, at most 2000 characters, prefixed with `[<id>]`: a downloaded package cannot write something after every tool the model calls.
  In mode 3 the hook is not skipped when the process is not there: an idle-reclaimed one is woken first, one restarting is waited for, and if it cannot come up within 30 s the call is refused (the differences table in §1).
  Event names and payload shapes are in §15 (Chinese version).
- **Progress**: `host.progress(call-id, text)` inside a tool call pushes to the topic `packages.progress`, and the UI shows it on that tool's row.
- **Spawned daemon**: the package's tools are served by the parent process on the daemon's socket, registered the same way as for every in-process instance (per connection: asked once when the daemon connects, and notified again when a package starts or stops),
  so the session calls it by the same name, and `/project`, progress and event hooks are all there, with permissions as usual (every call asks the person first). The daemon has no path to call back into this process's HTTP endpoint, so no credential is issued to it.
  An attached daemon belongs to someone else and registers nothing.

## 6. The frontend part (C): UI

### 6.1 How it runs: in the page, or in an iframe

| Trust | How the UI runs |
|---|---|
| `store` (store countersigned) | **Isolated iframe**: its surfaces (`[[surface]]`) and inline points (`[inline]`); not one `[[ui]]` module runs |
| `unsigned` (developer mode only) | Same |
| `trusted` (fully signed by a trusted publisher) | **In the page**: its `[[ui]]` modules, with the same privileges as compile-time UI (needs the `ui.page` capability); with `[interface] isolate = true`, or when it has no `[[ui]]` module, it also goes into an iframe |

This rule lives in exactly one place (`harnix_pkg::runs_in_frames`). An in-page module is at the same level as the page ([concept and architecture](concept_and_architecture.md)),
so it is given only to trusted publishers. Same on both carriers; only for a mode 3 extension, its session content is drawn as untrusted content.

### 6.2 Surfaces

A **surface** is a region of the shell, inside which the package's page is drawn in an iframe. An iframe suits a whole region and not hundreds of small widgets (one iframe per flow block cannot be afforded),
so small widgets are **inline points** (§6.5), which the shell draws from the declaration.

| Point | Where in the shell | Created when | Destroyed when |
|---|---|---|---|
| `space` | A space: its entry and center | First entered | The package stops (kept and hidden when left, to preserve state) |
| `space.sidebar` | The middle of that space's left sidebar | First entered | The package stops |
| `space.tab` | A tab of its right sidebar | First selected | The package stops |
| `space.secondary` | Its secondary bar | When opened (`secondary.open`) | Closed |
| `details.panel` | The right sidebar's detail view draws items of its own `kinds` | When an item is shown | The item changes |
| `settings.section` | A section in settings | Settings open on it | Settings close |
| `home.card` | A card under the new-conversation input (auto height) | The empty page shows it | Left |
| `modal` | A dialog the shell draws (`openModal`) | Opened | Closed |
| `sidebar.tab` | A kind of right-sidebar tab (kind `<id>.<surface id>`, into the guide page; the frame receives `{address, params, session}`) | That kind of tab is opened | The tab is closed |
| `conversation.view` | A view in the center other than the conversation, only when one of its own spaces is in the foreground | Switched to | Switched away |
| A point another extension defines (`<extension id>.<name>`) | Accepted only if the definer wrote `accepts: {surface: true}` in `definePoint` (such as `harnix-app.home.panels`); the frame receives the JSON-convertible part of the context the definer gives, with height set by content | The definer draws it | The definer stops drawing it |

- **The iframe**: `sandbox="allow-scripts allow-forms"`, without `allow-same-origin` (an opaque origin that cannot read the page's token, storage or cookies), and without
  `allow-popups` and `allow-top-navigation` (external links go only through `openLink`). `allow-forms` is not redundant: without it the form `submit` event does not fire at all,
  and the page's own forms cannot take input; where a form may submit to is governed by the CSP `form-action 'none'` (nowhere).
- **An iframe can navigate itself away, but cannot leave this origin.** Neither the sandbox nor the iframe's own CSP stops the page replacing itself with `location = "…"`; what stops it is the shell page's
  CSP `frame-src 'self'`: the iframe's navigation is checked against it too, and not one request goes to another host (LIVE pins this down), so a page cannot carry what it obtained to elsewhere in an address.
  It can still navigate to Harnix's own paths (the address reaches only this Harnix). On the iframe's second load the shell clears it at once (`about:blank`) and records one UI failure
  (visible in the extension-package tab and in diagnostics). This boundary depends on the shell page's CSP: a product that embeds the shell in another page and replaces this policy must hold it itself.
  At install time, a package with pages has this line in its disclosure (`frames`).
- **CSP**: every file under `/ext/<id>/ui/` carries `default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:;
  font-src 'self'; connect-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'`. **`connect-src 'none'`**:
  the page cannot reach the network, and data goes only through the bridge. The page has an opaque origin, so use classic scripts (`<script src>`): module scripts need CORS. UI files are public (an iframe carries no credentials).
- **The outer frame**: the shell draws a frame around every surface (title, loading, error, reload), and the package draws only what is inside. A crashed package looks like "this block errored, retry".
  Not saying `hello` within 15 seconds, 5 consecutive unanswered heartbeats (one per second), or a second page load (it navigated itself away) all count as failure; 3 failures within 5 minutes and the surface is set aside.
- **Resident surfaces** (a space's center and left sidebar, right-sidebar tabs) are drawn outside the React tree, overlaid on their slots, so state survives switching spaces and coming back.
- **Keyboard**: the shell's global shortcuts pressed inside an iframe are handed to the shell: the shell says which ones they currently are in the environment's `keys` (they follow when the person changes keys in settings;
  an old shell that does not say uses ⌘K, ⌘\, ⌘/); inside the shell's dialogs (modals, settings sections) Esc is also handed to the shell; and while a
  shell dialog is open, the iframe receives no key at all (the whole thing is inert). So a key lands in exactly one place.

### 6.3 The bridge and `@harnix/ext-sdk`

Once the page has loaded, the shell hands it a `MessageChannel` port through `postMessage` (once only, to this frame only), and after that everything goes through the port: requests, replies, events.
The protocol is `harnix-ui-bridge@3`; the page speaks `hello` first, and the shell answers which surface it is, the appearance, and the current session of its space. The protocol's definition is
`ui/packages/ext-sdk/src/protocol.ts` (both sides import it).

`@harnix/ext-sdk` is the small page-side SDK, with no framework dependency:

```js
// <script src="vendor/harnix-ext-sdk.js"></script> puts the SDK at window.HarnixExt; a bundled page does import { connect } from "@harnix/ext-sdk"
const ext = await HarnixExt.connect();                         // waits for the shell's port, hello
const notes = await ext.call("acme.notes.notes.list");
const off = ext.subscribe("acme.notes.notes", {}, (value) => draw(value));
if (await ext.confirm("Delete every note?", { danger: true })) await ext.call("acme.notes.notes.clear");
ext.onEnv((env) => (document.documentElement.dataset.theme = env.theme));
```

`vendor/harnix-ext-sdk.js` is the classic script built from `@harnix/ext-sdk` (`pnpm --filter @harnix/ext-sdk build`, output
`ui/packages/ext-sdk/dist/harnix-ext-sdk.js`, global `HarnixExt`); a page that is not bundled copies it into its own `ui/`; `@harnix/ext-kit` is the same
(`dist/harnix-ext-kit.js`, `harnix-ext-kit.css`). A bundled page just `import`s the package. Showcase carries these three (`ui/frame/vendor/`),
and `node tests/app-ui-vendored.mjs --write` rebuilds and copies them over.

What it does on its own once connected: answers the shell's heartbeat; reports its height for surfaces whose height the shell sets by content (`home.card`, settings sections, modals); hands the shell's keys to the shell; reports errors the page did not catch
to the shell's diagnostics. All methods are in §20 (Chinese version).

**What a page cannot get**: the page's token, the shell's connection, the DOM, other extensions' names, the clipboard (`copy` is written by the shell). It can only ask the shell to do things, and the shell does only what the manifest lets it ask:

- **Data**: its own `<id>.*`, plus what `[interface] calls` lists; topics likewise (`topic:<name>`). `[interface] calls` is an **allowlist**
  (the shell's `@harnix/ext-sdk` `admits` and `harnix_pkg::surface::admits` are the same rule); the shell first checks the name against the manifest,
  then every call and subscription enters the router **carrying this extension's id**: the router takes "what the page (a device) may do ∩ what the manifest lists", and narrows by that row's scope to its own space and the sessions there.
  The narrowing is on the server, not dependent on the shell:

  | Name (examples) | Restriction |
  |---|---|
  | `harnix.sessions.list` | Lists only its own space: if `space` is not written it fills in its own, and writing another space is refused |
  | `harnix.session.send`, `harnix.session.tasks`, `engine.session.get`, `engine.session.history`, `engine.session.entries`, `harnix.session.interrupt`, `topic:harnix.session.tasks` | `session_id` (plus `instance`) must be a session in its own space |
  | `harnix.spaces.list`, `topic:harnix.spaces` | No session involved, passed through as is |

- **Sessions**: only in the package's own space: a session created by `harnix.session.create` belongs to its first `[[space]]`, and `session.open` opens only sessions of its own space;
  session names called through `call` likewise reach only sessions of its own space (the table above).
- **The shell's hands**: `spaces.switch`, `sidebar.openTab` / `sidebar.openResource` (right sidebar: opens only its own tab kinds, and `openTab` also selects a tab of its own space), `secondary.open` / `close`, `settings.open` (its own section),
  `composer.insert`, `badge` (lands on its own space's entry), `notify`, `copy`, `openModal` (its own modal), `confirm`, `openLink`, `upload`.
  `confirm` is a dialog the shell draws, so a package cannot fake a confirmation; `openLink` needs `[interface] links` and asks the person every time; `upload` is carried out by the shell, which answers with the path saved on disk, to be an attachment of the next message.
- A **refused** request answers `refused` and is recorded in settings → diagnostics under "recently refused UI requests" (this page's only, cleared on refresh).

### 6.4 `@harnix/ext-kit`

The shell's tokens (colors, spacing, corner radius, font size) plus the CSS and light DOM functions of a few basic parts (button, input, field, table, card, empty state, loading, notice),
bundled into the package's own pages; `follow(ext)` makes theme and language follow the shell. React is optional: it does not depend on React. Showcase carries the files built from both
(`ui/frame/vendor/`).

### 6.5 Inline points

| Point | What the manifest says | What the shell does |
|---|---|---|
| `[[inline.tool_row]]` | How one tool's row looks: glyph, title template (`{input.<path>}`, `{result}`), what follows the title (`result` or `input.<path>`), whether the result is collapsed (collapsed by default) | Draws it with its own tool-row component |
| `[[inline.flow_block]]` | A kind of extension entry the package writes (`kind` is the entry's event name; the entry's namespace is its extension id) drawn as a card: title, Markdown body, key-value rows (at most 12), buttons (at most 4, calling its own method given to devices, optionally `confirm` first, showing `done` when finished) | Draws the card; a button click calls the method through the page's connection. To write entries, `calls` must contain `harnix.session.entries.append` |
| `[[inline.command]]` | A `/` command or an `@` source | The command menu works as usual, with candidates from the backend method `<id>.complete` (it must be declared) |
| `[[inline.sidebar_group]]` | How one of its spaces groups sessions: by `scene`, by a field of the session row (`field`), or by asking a backend method (`method`: `{space, sessions}` → `{groups}`); `other` is the group none belong to | The shell orders and draws |
| `[[inline.session_action]]` | An action on a session: title, glyph, placed in the session header (`header`) or the menu (`menu`), clicking calls its own method with `{instance, session_id, space}`, optionally `confirm` first | The shell draws the button and calls the method |
| `[[inline.shortcut]]` | A shortcut: a key (one, or `{mac, other}`), title, calls its own method or opens its own surface (`modal:<id>`, `sidebar.tab:<id>`) | The shell registers it and lists it in the command palette |

Text can be a string, or given per language (`{ en = "…", zh-CN = "…" }`). Every item is checked against the rest of the manifest: the methods of buttons and groups must be ones it gives to devices, a command must have
`complete`, a card must have `harnix.session.entries.append`, and a tool row's tool must be one the manifest's `[[tool]]` lists. Commands and grouping by method state in the install disclosure "it will know what you type for
its commands" and "it will know the sessions of this space".

### 6.6 `[[ui]]`: in-page modules

A trusted publisher's UI may be in-page ES modules, written the same way as an Agix plugin's `[[x-harnix-ui]]` (contribution-point API 5, taking React from the page's import map, see [native extensions](harnix-ext.en.md)).
They have the same privileges as compile-time UI, so they take effect only for `trusted`; `[[ui]]` in store and unsigned packages does not run, and their surfaces run instead. Showcase carries both: when trusted the module runs,
otherwise the surfaces run. The shell `import()`s a module by the address listed, with no credential on it: a package's own `/ext/<id>/ui/` wants none, and an Agix plugin's `/ext/plugins/ui/` takes the page's session cookie
(`HttpOnly`, `SameSite=Strict`; set with the page when the page carries the token, and the same cookie a launch link gives), so the token never appears in `import.meta.url` or in logs.

### 6.7 During development

Under `[ext.packages] dev = true`, when an unsigned package's `ui/` changes (`runtime.ui_rev`), the shell reloads its iframe. When the package stops, its iframes are withdrawn with it.

## 7. Trust tiers

| Tier | When | UI | Who can install |
|---|---|---|---|
| `store` | The store's countersignature verifies against the store public key this Harnix carries; **or** the signature is genuine and covers every file, and the publisher was trusted by the **user** ticking "trust this publisher" in the install dialog (the user trust table, below) | iframe | Any product with `packages` |
| `trusted` | Its public key is the one the profile's `[ext.packages.trusted_publishers]` writes for this publisher, and its signature covers every file — for one that came through the store, every file except the compiled artifacts the store added (the artifacts are countersigned by the store) | In the page (iframe optional) | A product that has configured this publisher |
| `unsigned` | There is no `SIGNATURES` | iframe | Only a process with `[ext.packages] dev = true`, and only from a file |

This is the **package's** trust tier (how the UI runs, who can install); its trust inside the kernel is `Consent`: the `calls` and its own name in the consent record, plus the scope narrowed by space.

- The tier is decided by the signature at install time and written to the install record (`parts.trust`); the files on disk are verified again at every startup.
- When the publisher is trusted, it is `trusted` whether or not it came through the store: if the store countersignature verifies and the publisher is also trusted, the result is `trusted`, not `store`.
- When the store countersignature is by an unknown store key but the publisher is trusted and signed everything, it also counts as `trusted`.
- In developer mode, a signature that fails verification is always refused and is not treated as `unsigned`.
- **A publisher the user trusts** (the store transition period, the first route while the store is not yet set up): installing from a file a package whose signature is genuine and covers every file, but whose publisher nobody trusts, the install dialog discloses as usual,
  with one more option, "trust this publisher" (`trust_offer: {publisher, key}` in the disclosure; what is disclosed is how it looks after trusting, and `trust` is `store`). Only after ticking it and then consenting is it installed and trusted:
  `packages.installFile {path, consent: <digest>, trust_publisher: true}`; consenting without ticking, or ticking while consenting to a different digest, neither installs nor trusts. The trust is recorded in the state directory at
  `ext/packages/data/user-trust.json` (0600, `{publisher, key, at_ms}`), **not** in the profile's `[ext.packages.trusted_publishers]`, and can be revoked in settings:
  `packages.trustedPublishers` lists them (with the packages installed on the strength of it), `packages.untrustPublisher {publisher, key}` revokes, and the packages installed on its strength are disabled with the reason stated and cannot start afterwards (every startup re-verifies against the current table).
  It **reaches only the `store` tier, not `trusted`**: the UI is only in an iframe, an agent part that carries `[[x-harnix-ui]]`, `[[mcp]]` or tool-rewriting script hooks is refused (same as `store`), and `[[ui]]` modules do not go into the page.
  The record has `parts.via = "user"`. **One thing to know**: this publisher's `.cwasm` is native code he compiled himself, and the product has no compiler and cannot recompile it — so trusting him means letting the component he compiled run in this process (in mode 3, in a sandboxed process); the install dialog says so.

## 8. Signatures

`SIGNATURES` lists the sha256 of every file in the package, and two parties sign this table:

- The **publisher** signs the files it made with its own ed25519 key (manifest, `ui/`, `agent/`, the portable component; a trusted publisher may also sign artifacts it compiled itself); the same path may appear only once in the publisher's signature, and when trusted, the set it signs must be exactly equal to the files in the package;
- The **store** checks the publisher, compiles the component for every engine it serves, and then countersigns the whole table — together with the publisher's signature and the compiled artifacts it adds (it may add only those). A `.cwasm` the publisher signed in itself is not countersigned by the store (`countersign` refuses), and `store`-tier verification refuses it too: native code is compiled only by the store, or answered for by a trusted publisher.

One file more, one fewer, or one changed is refused, and says which. When a `.cwasm` is read in to be loaded, it is compared once more against the sha256 in the signature: what is deserialized is exactly what was signed.
In mode 3 the host core does not verify signatures and only checks `cwasm_sha256`; verification is the product side's job (it has just verified before starting the process).
`harnix-pack keygen / sign / verify / countersign` (§10) do this.

## 9. Store and consent

The extension-package store and consent are done by `packages`, independent of the carrier; the store's interface (catalog format, artifact addresses, signatures, publishers and the cloud service) is in `store-api.en.md`.

- **Catalog**: a static `index.json` (`https://`, or a local `file://`; `http://` is refused), the profile's `[ext.packages] store`, and the built-in one if unset. It lists each package's versions,
  `harnix_api`, required capabilities, signing keys, and one package per engine fingerprint (address, sha256, size). What is downloaded is checked against the sha256 it lists first, then against the package's own
  `SIGNATURES`; the capabilities and keys in the catalog are only for showing to the person before download. The catalog is re-read on every query.
- **The catalog is signed and expires**: the store signs the whole catalog with its key (the one that countersigns packages, one of the store public keys this Harnix carries) (`signature: {key, signature}`,
  over everything except `signature`, as compact JSON with sorted keys), and after `expires` (`YYYY-MM-DDTHH:MM:SSZ`, UTC) it is no longer trusted. Unsigned, signed with a key not carried here,
  a signature that does not match, no `expires`, or expired: the catalog is always refused (`catalog`, `install` and `update` all answer `REFUSED`, saying which). So whoever serves the catalog for the store
  (a CDN, a mirror, a man in the middle) can at most impersonate with an old catalog until it expires, and cannot delete the revocations in the catalog either. A `file://` catalog must be signed too.
- **Revocation**: a version can carry `revoked: "<why>"`, and a package can carry `min_version` (the store supports only this version and later). Revoked versions and those older than `min_version` are no longer installed from the store
  (not even by naming them), and "latest" skips them; for ones already installed, `catalog` marks `installed_revoked` (why) on that package, and the install record notes it as well (`revoked` in `list`),
  but does not stop it — whether to stop it is up to the person.
- **Download**: redirects on `https://` are followed only to `https://`, at most 5 times; reqwest 0.12 by default follows from `https://` to `http://`, and this is explicitly replaced here.
- **Install**: `packages.install {id, version?}` is two steps. The first answers the **disclosure** (publisher, signature, version, every capability required, the names the UI may call, whether it goes into the page,
  what inline points will know; `net_local` — it can reach services on this machine or the local network, `events` — it will see the name and arguments of every tool call,
  `frames` — it has its own pages, running isolated, each one a line; and one line for each instance an agent package installs into) and a digest, and installs nothing; call again with `consent: <digest>` to install.
  If what is to be installed changes in between (the package, the signature, the version to replace), it is disclosed again. Consent is stateless: the second call downloads again and verifies the signature again. **The disclosure is given on both carriers**, with the same content.
- **Install order**: verify signature → unpack to `<state dir>/ext/<id>/<version>/` → the carrier installs `agent/` into the declared instances (in mode 3, its own engine) and copies skills → the carrier registers methods, topics, spaces and tools via `HostApi::registrar()`
  → load the component and the backend `init` → publish the UI. If any step fails, everything rolls back, and only this one package stops.
- **Upgrade**: `packages.update {id, version?, allow_downgrade?}` to the store's latest (or the given) version. Consent is needed only when the new version asks for more capabilities, and the disclosure lists only the extra ones; on failure the original version stays,
  and data is kept. Putting the original version back reinstalls its Agix package and the install record is rewritten accordingly; if the original version cannot be put back either, the record is marked disabled (`enabled: false`) and a `reason` is written.
- **Downgrade**: a given version older than the installed one is refused without `allow_downgrade: true`; with it, it is disclosed (`update.downgrade: true`), and consent is needed whether the capabilities asked for are more or fewer.
  An upgrade with no version given only goes forward, and when the store's "latest" is older than the installed one it answers `up_to_date`. The old version may be exactly the vulnerability the new version fixed, so going back happens only when a person says so explicitly. The UI does the same: when the store's latest in settings is older than the installed one, that row's button reads "go back to <version>",
  and clicking it asks with `allow_downgrade`, and the downgrade warning in the disclosure must be consented to before it goes back.
- **Uninstall**: `packages.uninstall {id}`: stops, withdraws everything the install put in (Agix plugin, skills, UI), deletes its directory, data included.
- **Clear data**: `packages.clearData {id}`: deletes only what it stored (the data directory under `run/` and kv); one that is running is stopped first and started again after clearing (`init` starts from empty).
- **Install from file**: `packages.installFile {path, replace?, ask?, consent?}`: a signed package is installed after signature verification; an unsigned one only when `[ext.packages] dev = true`. It follows the store's `install` (`ask` only says so in the first call, and works the same with or without it):
  the first call answers only the disclosure and a digest (`consent: "required"`) and installs nothing; call again with `consent: <digest>` to install, and if the file changes in between it is disclosed again (`changed: true`). Installing from file in settings takes exactly this path;
  there is no "direct install": only `replace: true` (the developer's reinstall) does not ask. It is also honored only under `dev`, is not used together with `ask` or `consent`: if the same id is already installed it takes the update path and swaps this file in (an identical version is fine), data and the consent in the record are kept; without `dev` it is refused.
- **UI**: settings → extensions (`@harnix/packages`: install from the store or a local `.hxp` file, upgrade, uninstall, enable and disable, consent, data size and clearing; the disclosure is a modal, the same for both ways of installing, [Harnix app](harnix-app.md) §7.6), and "extension-package health" in settings → diagnostics (view only, [Harnix app](harnix-app.md) §12.1).
  A mode 3 row carries a "no sandbox" mark (when the sandbox is not applied), and `off` and `unavailable` are red with the reason.
- A product may swap in its own store (`[ext.packages] store`) and trusted publishers, or not open a store at all and only install local files with `installFile` (signed ones are still verified, unsigned ones only in developer mode; "Install…" in settings → extensions is this).
- When the store cannot be reached (not set up yet, domain unreachable, offline), the "Store" tab in settings says "the store is coming soon" and points to "install from file", and does not put the network error in front of the person as is; other errors (catalog signature failure, revoked) are shown as usual.

## 10. The `harnix-pack` tool

The command line for authors and the store (`cargo build --release -p harnix-pkg --features compile --bin harnix-pack`, with the compiler; for the `dev` subcommand use `--features dev`, which includes `compile`):

| Command | What it does |
|---|---|
| `new <dir> --id <publisher.name> [--title <t>] [--with agent,ui]` | Start a package: manifest, a `tools-ext` component with one tool `hello` (`component/`, WIT at `component/wit/ext.wit`, the manifest's world uses the manifest constant `WORLD_TOOLS`), README; the `build` layer compiles it every time. `--with agent` also scaffolds the A part: `agent/plugin.toml` (the plugin name is the id with `.` replaced by `-`), a function `describe`, a skill that explains the `hello` tool, and `[agent]` in the manifest; `--with ui` also scaffolds the C part: `ui/frame/index.html`, `app.js`, and a `[[surface]]` for a `home.card` in the manifest. A package with all three parts starts from one command; how to write each part other than the component is in §5 and §6 |
| `build <package dir> [-o <dir>]` | Runs `cargo build --release --target wasm32-wasip2` in `component/`, then compiles for this engine (baseline CPU) into `build/`; checks that the component's tools agree with the manifest's `[[tool]]`; warns, without refusing, about constructs that depend on carrier differences (`fs=${project}`, `events` combined with `resident=on-demand`, `[[x-harnix-ui]]` and `prompt.block` in `agent/`); prints the `.wasm`, `.cwasm` and fingerprint |
| `pack <package dir> [--wasm <component>] [--build] [-o <out.hxp>]` | Packs: manifest, `ui/`, `agent/`, both forms of the component; default `<id>-<version>.hxp`. If a `[[surface]]`'s page mentions `vendor/harnix-ext-sdk.js`, `vendor/harnix-ext-kit.js` or `vendor/harnix-ext-kit.css`, packing puts the files **bundled with this `harnix-pack`** into `vendor/` next to the page (the author need not copy them; if the directory has a different one, the bundled one still goes into the package, and stderr says `note:`), so a package is always against the bridge of the Harnix version that packed it. The bundled files (`crates/pkg/assets/vendor/`) are byte-identical to showcase's copies (checked by `harnix-pkg`'s tests), and showcase's copies match the build output of `@harnix/ext-sdk` and `@harnix/ext-kit` (`node tests/app-ui-vendored.mjs`, run by the frontend check) |
| `keygen <key file>` | Generates an ed25519 key: the file holds the private key (0600, not overwritten), and the public key is printed in hex |
| `sign <package> --key <key file> [-o <out>]` | Signs every file as the publisher |
| `verify <package> [--store-key <hex>]… [--trust <publisher>=<hex>]…` | Verifies, prints id, version and trust tier |
| `countersign <package> --key <store key> [--artifact <x.cwasm>]… [-o <out>]` | For the store: checks the publisher's signature, adds compiled artifacts, countersigns |
| `index <store dir> --key <store key>… [--name <name>] [--days <days>] [--sequence <n>]` | For the store: writes `index.json` from `packages/*.hxp`, signs it, expiring after `--days` days (default 14); writes `issued` and `sequence` (one more than the existing one, `store-api.en.md` §5) |
| `sign-index <index.json> --key <store key>… [--days <days> \| --expires <time>] [--sequence <n>]` | For the store: re-signs after the catalog was changed (revoking a version, raising `min_version`); even unchanged it must be re-signed and re-published before it expires; `sequence` goes up by one by default; during a key rotation give `--key` twice, the old key first (`store-api.en.md` §4.4) |
| `fingerprint` | Prints this engine's fingerprint |
| `dev <package dir> --url <address> [--token-env <variable>] [--once]` (feature `dev`) | Development loop: whenever a file in the directory changes it builds and packs, then `packages.installFile {path, replace: true}` swaps it into the running Harnix (which must have `[ext.packages] dev = true` on), and prints this package's row in `packages.list` and the latest extension log; the token is read from the variable `--token-env` names (default `HARNIX_TOKEN`); `--once` runs one round only (§0) |

Toolchain: `rustup target add wasm32-wasip2`; rustc's wasip2 linker produces the component directly, and nothing else is needed.

## 11. Testing

| What to test | How |
|---|---|
| UI pages | `createMockHost({ ext, point, calls, methods, requests, … })` from `@harnix/ext-sdk/mock`: the page does `connect({ port: host.port })`, unit-tested without Harnix; `host.requests`, `host.refused`, `host.publish(…)`, `host.setEnv(…)` |
| The component | Write it like Rust unit tests; `harnix-pack build` produces the artifacts |
| The whole package against a real product | LIVE: add `[ext.packages] dev = true` to the profile (for mode 3 also `carrier = "process"`), `packages.installFile {path}` to get the disclosure and digest, then call again with `consent` to install your `.hxp`, then call its methods, subscribe to its topics and create a session so the Agent uses its tools, like any client |
| The turn where the Agent uses a tool | A hand-made recording: the model calls `ext__<id>__<tool>`, see [testing](testing.md) |

```ts
import { startHarnix, connect } from "@harnix/testkit";

const backend = await startHarnix({
  bin: process.env.HARNIX_BIN,
  profile: "[ext.packages]\ndev = true\n",
  replay: true,
});
const api = await connect(backend);
const asked = await api.call("packages.installFile", { path: "/abs/path/acme.notes-0.1.0.hxp" });
await api.call("packages.installFile", { path: "/abs/path/acme.notes-0.1.0.hxp", consent: asked.digest });
await api.call("acme.notes.notes.add", { text: "hi" });
```

How Harnix itself tests extension packages (`--carrier` run once per carrier, contract tests, the host core's loopback, the store's mock keys, sandbox probes) is in [testing](testing.md) (Chinese).

## 12. Example: showcase

`examples/packages/showcase` (id `example.showcase`) has one of everything: a backend with methods, topics and two spaces; tools (echo, count, read project, slow, vetoed…);
event hooks; an agent package (the command `showcase-steps` and the function `describe`) with a skill; in-page modules and every surface; and four kinds of inline point. [Its README](../examples/packages/showcase/README.md) says what each part is
and how to build and pack it. Harnix's LIVE suite tests everything against it.

---

# Part two: interface reference

The interface reference (§13 version, §14 manifest fields, §15 WIT, §16 `packages.*`, §17 topics, §18 who may call what, §19 profile `[ext.packages]` and `[ext."<id>"]`, §20 the bridge `harnix-ui-bridge@3` and `HarnixExt`, §21 errors, §22 names, §23 directories) is in the [Chinese version](harnix-ext-package.md#第二部分接口清单). Section numbers in this guide that point to §13 onward refer to it.
