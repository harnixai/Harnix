# Showcase

One of everything a runtime package can bring to this Harnix, in one package — the sample
the LIVE suites install (`tests/live/api/packages-runtime.spec.ts`, `tests/live/api/packages-backend.spec.ts`,
`tests/live/ui/packages.spec.ts`, `tests/live/api/packages-inline.spec.ts`, `tests/live/ui/packages-inline.spec.ts`, and for its
isolated interface `tests/live/api/packages-frames.spec.ts`, `tests/live/ui/packages-frames.spec.ts`), and the one the store
suites sign, list in a mock store and install
by name (`tests/live/api/packages-store.spec.ts`, `tests/live/ui/packages-store.spec.ts`).

| Part | Where | What it shows |
|---|---|---|
| Manifest | `harnix-ext.toml` | the id; the capabilities it asks for (`storage_mb`, `fs`, `net`, `env`, `calls`); one `backend-ext` component; its `[[method]]`s (with a params schema), `[[topic]]`s and two `[[space]]`s (its board, and its chats); `[config]`; its interface module; its isolated interface (`[interface]`, `[[surface]]`); where its agent package goes; and what the shell draws for it inline (`[inline]`, below) |
| Backend | `component/` (Rust, `wasm32-wasip2`), `backend` | one resident instance: a board of notes in the key-value store (`notes.add` / `list` / `clear`, published on the `notes` topic), a counter in its own memory (`counter.bump`), a timer that publishes `heartbeat` (`timer.start`), `fetch` (slow work started, then reported: it answers with a job at once, and a timer makes the request — `host.http-request`, to the one host in `net` — and publishes it on `fetched`), `session.start` (creates a session in its space and sends it a prompt, as `module:example.showcase`), `overreach` (a call its `calls` does not list), `state`, `card.post` (a card in a session's flow), `complete` (its commands' candidates), `sessions.group` (its space's groups), and `spin` / `crash` (a timeout recycles the instance; a crash rebuilds it once, a second sets the package aside). `init` subscribes to `harnix.sessions.status` |
| Tools | `component/`, `tools` | `echo`, `count` (key-value storage), `config` (`host.config()`), `read_project` (the session's project, read-only), `slow` (progress, cancellation), `vetoed`, `crash` (a trap: three in a row set that tool aside, and only it), `board` (the backend's state, asked for with `host.call`: a tool's instance cannot see the backend's memory) |
| Event hook | `component/` (`events`, `[events]`) | refuses the tool its configuration names (`blocked_tool`); offered the calls of its own tools only, as `[events] tools = "own"` says |
| Agent package | `agent/plugin.toml` | its Agent part: a QuickJS `prompt.block` (`scripts/block.js`), an agent type, `showcase-guide`, a command, `showcase-steps` (`scripts/commands.js`: `showcase-steps` or `showcase-steps step 2` through the RunExt tool, or `/showcase-steps` typed in the composer, read-only), and a host-only function, `describe` (`scripts/functions.js`), which the backend's `agent.describe` method calls with `host.call-function`. Calls go one way: the backend calls the function, and nothing in the agent package calls the backend or Harnix. The event hook is also told when a turn settles in its own spaces (`[events] on`) |
| Skill | `agent/skills/showcase-tour/` | put in the package's own skills directory, which the sessions of its spaces read, and taken out with it |
| Interface, in the page | `ui/showcase.js` (`[[ui]]`) | a `home.card`, and the showcase's space: the board, which calls the backend's methods and draws what its topics push — over the page's own connection, on the shell's React, with its own strings. Runs only when a publisher this Harnix trusts signed the package |
| Interface, in frames | `ui/frame/` (`[interface]`, `[[surface]]`) | the same, and more, in isolated frames: every surface the shell offers — the space's centre (the board), its left column, a right-column tab, its second panel, a details panel, a home card, a settings section, a modal — drawn by one page on `@harnix/ext-sdk` and `@harnix/ext-kit`, through the shell's bridge only; and a second space, `example.showcase.chats`, with no page: the conversation in its centre, and the shell's session list, grouped, on its left. How it runs when it is store-signed or unsigned (see below) |

A session sees the tools as `ext__example_showcase__<tool>`; each one asks before it runs. A
daemon this Harnix spawned sees them by the same names: this process registers them on the
daemon's socket, and the call runs here — the daemon runs no WebAssembly of its own.

## Drawn by the shell: `[inline]`

What a store package's interface cannot do in the page — it runs isolated — the shell does for
it, from the manifest alone; no code of the showcase's runs for any of this:

| Point | In the manifest | What the shell draws |
|---|---|---|
| `tool_row` | `echo` and `count`: a glyph, a title from the call's input (`{input.text}`), the result after it; `echo`'s unfolded | their calls' rows in the flow |
| `flow_block` | the kind `card`: a title, two fields and a Markdown body from the entry's payload (`{payload.…}`), and two buttons | a card for every entry `card.post` appends (`harnix.session.entries.append`, in its `calls`). "Count one more" asks first in the shell's own dialog, then calls `counter.bump`; "Pin the title on the board" calls `notes.add` with the card's title. What came back is shown in the card (`done`, `{result.…}`) |
| `command` | `/showcase` and `@notes` | the composer's menus as they are, with the candidates `complete` answers: `/showcase-bump` and `/showcase-clear` run those methods when chosen; `@notes` offers the board's notes matching what is typed |
| `sidebar_group` | its second space, `example.showcase.chats`, `by = "method"` | that space's sessions in the left column, grouped as `sessions.group` answers: those it put a card in, and the rest (`other`) |

Every text is a string or one per locale (`{ en = "…", zh-CN = "…" }`). A point that does not hold
together is refused at install, by name: a placeholder of a root the point does not have, a button
calling a method that is not its own or not a device's to call, a command without `complete`, a card
without `harnix.session.entries.append` in its `calls`, a row for a tool its component does not list, a
grouping for a space whose left column is the package's own `space.sidebar` frame (a space's
left column is the shell's session list or the package's frame, never both: that is why the
showcase has a second space, `example.showcase.chats`, a conversation space the shell draws). The
installer says what the showcase is told through them — what is typed for its commands, its space's
sessions — a line each.

Try it: with the showcase installed, `example.showcase.card.post {"session_id": "<an open
session>"}` puts a card in that session's flow.

## The backend's methods

`example.showcase.<method>`, in the authorization table like any method: the page calls them
under its token (they are declared for `device`), and the package itself always may (its
`board` tool asks `state`). `state` is also open to modules. The params of `notes.add`,
`timer.start`, `fetch` and `session.start` are checked against the schema in the manifest before
the backend sees them. A client subscribes to `example.showcase.notes`,
`example.showcase.heartbeat` and `example.showcase.fetched` with `harnix.topics.subscribe`.

`fetch` is the shape for work that waits on something slow. A backend's calls come in one at a
time, and a `handle` waiting on the host still holds the backend; made inside `handle`, the request
would keep its caller waiting as long as the host takes, and past `timeout_ms` the backend is
recycled. So `fetch` only arms a timer and answers `{job, url, started}`; the timer makes the
request and publishes `{job, url, status, body}`, or `{job, url, error}`, on `fetched`.

What the backend does as itself is admitted against its `calls`: `harnix.session.create`, `harnix.session.send`, and
the topic `harnix.sessions.status`. Anything else — `overreach` tries `packages.uninstall` — is
refused, on the record (`harnix.audit`, subject `module:example.showcase`), and listed in
Settings → Diagnostics, "Packages as they run", with the package's VM health.

## Resident, or idle

The showcase's backend stays up while it runs: its manifest has no `[backend]`, which is
`resident = "always"`, and it subscribes in `init` anyway. A package whose backend need not
stay up says

```toml
[backend]
resident = "on-demand"
idle_secs = 600   # the default; 60 at the least
```

and its backend is stopped (its `stop` runs) once it has held no subscription, no timer and no call
— a method, a tool call or its hook — for `idle_secs`. Settings → Diagnostics ("Packages as they run")
and `packages.list` say `hibernating`, which is neither a fault nor a recycle. The next method call
starts it again: `init` runs, what it kept in its key-value store is there (the board), and what it
held in memory is not (the counter). Two calls at once start one instance. Its tools run in an
instance of their own either way, so a tool call wakes nothing unless it calls the backend, as
`board` does.

The LIVE suites try this on the showcase itself, made on-demand in the test with
`watch_sessions = false` (so `init` subscribes to nothing): `tests/live/api/packages-idle.spec.ts`.

## The interface, in frames

Who signed the package decides where its interface runs: a publisher this Harnix trusts, in the
page (`ui/showcase.js`); anyone else — the store, or nobody — in isolated frames, and
`ui/showcase.js` does not run at all. A trusted package runs in frames too with `isolate = true`
under `[interface]`.

`ui/frame/index.html` is every surface: the shell tells it which one it is when it connects, and
`surfaces.js` draws that one. Each frame is sandboxed (`allow-scripts allow-forms`: an opaque
origin, no storage, no cookies, the page's token out of reach) and served under a policy with
`connect-src 'none'`, so everything goes through the shell's bridge (`harnix-ui-bridge@3`):

| On the board | What it does through the bridge |
|---|---|
| Pin it / Compose… | `example.showcase.notes.add`; Compose opens its `compose` modal (`openModal`), which answers the note |
| a note | its second panel (`secondary.open`), with the note as params |
| Count one more / Start the heartbeat | `counter.bump`, `timer.start`; the `heartbeat` topic, here and in the right column's tab |
| Reach too far | `packages.list`, which its `[interface] hub` does not list: refused, and listed in Settings → Diagnostics, "Packages as they run" |
| Clear the board | the shell's own confirmation (`confirm`), then `notes.clear` |
| Say hello | a notice under the showcase's name (`notify`) |
| Crash | the page goes away; the shell's frame says so and offers a reload. Three in a row set it aside |

The left column counts the space's notes and sessions (`harnix.sessions.list`, in its hub) and starts
a session there (`harnix.session.create`); the space's entry carries the number of notes (`badge`); the
card's link opens only after the shell asks (`[interface] links`). Theme and language follow the
shell's (`HarnixKit.follow`).

`ui/frame/vendor/` is `@harnix/ext-sdk` and `@harnix/ext-kit` as built (classic scripts: a frame's
origin is opaque, and a module script would need CORS). `node tests/app-ui-vendored.mjs --write`
builds them again; the front-end check fails when they are stale.

Under `[ext.packages] dev = true`, an unsigned package's frames reload when a file under its
installed `ui/` changes (`<state dir>/ext/example.showcase/0.1.0/ui/`, `packages.list` → `dir`): edit
there, and the page follows.

## Build and pack

You need the `wasm32-wasip2` target (`rustup target add wasm32-wasip2`) and the packing tool,
which links the engine's compiler and so is never part of the product:

```sh
cargo build --release -p harnix-pkg --features compile --bin harnix-pack --target-dir target/packages
target/packages/release/harnix-pack pack examples/packages/showcase --build -o showcase.hxext
```

`--build` runs `cargo build --release --target wasm32-wasip2` in `component/` (or give an already
built component with `--wasm <file>`); `pack` compiles it for this machine's engine and zips the
manifest, `ui/`, `agent/` and both forms of the component. It prints the package's path and the
engine fingerprint: the package installs on a Harnix whose engine reports the same one
(`packages.list` → `runtime.fingerprint`; `harnix-pack fingerprint` prints it too).

`harnix-pack build examples/packages/showcase` does the first half alone: the component, and its
artifact compiled for this engine, in `build/`. Artifacts are compiled for the target's baseline
CPU, so one built here loads on any machine of the same target triple.

## Install, unsigned

A Harnix built with the `wasm` feature (on by default), and a profile that runs unsigned packages
(`dev = true`, for developing a package):

```sh
cargo build --release -p harnix-cli --target-dir target/packages
cat > /tmp/ext.toml <<'EOF'
[ext.packages]
dev = true

# Optional: set over the package's own [config].
[ext."example.showcase"]
greeting = "hello from my profile"

# Optional: the secret its `env` declares. Only here — never this process's environment.
[ext.packages.secrets."example.showcase"]
SHOWCASE_TOKEN = "anything"
EOF
target/packages/release/harnix --profile /tmp/ext.toml
```

Then, from any client: `packages.installFile {"path": "/abs/path/showcase.hxext"}` answers what the package would be granted and a digest; the same call with `"consent": "<that digest>"` installs it. New
sessions have the tools, the prompt block, the agent type and the `showcase-steps` command; the home screen has the card, and
the left column the showcase's space. `fetch` reaches `api.showcase.test` only (any port), a name
nothing answers for: point `HTTP_PROXY` at something that does to try it (the LIVE suite does). A
host on this machine would do as well, but the installer warns about one and the store does not
countersign it. `state` reports `secret_set: true` when the profile sets `SHOWCASE_TOKEN` for it.
`packages.disable` / `enable {"id": "example.showcase"}` switch it, `packages.clearData`
deletes its stored counts, notes and cards and starts it again from nothing, `packages.uninstall`
takes it out, its stored counts and notes with it. Settings → Extension packages does each of these, and
shows its permissions; its space in the left column carries the package mark (the same page
turns it off). After a second crash the package is set
aside (`packages.list` → `runtime.state: "faulted"`); `packages.enable` starts it again.

## Sign, publish, install by name

A signed package runs without `dev`. Its publisher signs every file; a store checks that
signature, adds the components it compiled, and countersigns:

```sh
T=target/packages/release/harnix-pack
$T keygen publisher.key                       # prints the public key
$T sign showcase.hxext --key publisher.key
# The store's side:
mkdir -p store/packages
$T countersign showcase.hxext --key store.key -o store/packages/example.showcase-0.1.0.hxext
$T index store --name "My store"              # store/index.json
```

A Harnix installs a package countersigned with the store key it carries built in, or one a
publisher it trusts signed in full:

```toml
[ext.packages]
store = "https://store.example.com/index.json"   # or file:///…/store/index.json

[ext.packages.trusted_publishers]
example = ["<the publisher's public key>"]
```

`packages.catalog` lists what the store has for this Harnix's engine.
`packages.install {"id": "example.showcase"}` downloads the newest version, checks it against
the sha256 the index lists and against its signatures, and answers what the package asks for
and a `digest`; the same call with `"consent": "<digest>"` installs it. `packages.update` lists
only what a newer version asks for beyond the installed one, and asks again only then. Settings →
Extension packages does the same in the page.
