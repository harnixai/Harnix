# harnix-desktop: the desktop shell for a Harnix application

[中文](README.md)

> Reader: someone who wants to turn their own Harnix application into a desktop program. For why it is
> designed this way, see [Concept and architecture](../../docs/concept_and_architecture.md) (Tauri is only the shell).

A Tauri 2 window containing the web interface the application itself serves. **The shell does only three
things: the window, the child process, the configuration.** Everything the application does (calls, events,
uploads) is the page's own HTTP/WS to the server, exactly as in a browser tab. So the application in the
shell and the application in a browser are one product: the same interface, the same admission path, the
same tests.

Two ways to connect (the shell's `mode`, unrelated to Harnix's mode 1 / 2 / 3):

| Connection | What the shell does | Where the page comes from |
|---|---|---|
| **Local** `local` | Starts the application binary as a child process (a configured path, or a bundled sidecar), waits for it to be ready, and opens a one-time launch link | `http://127.0.0.1:<port>/` |
| **Remote** `remote` | Opens the configured address | Harnix on another machine, `https://host:port/` |

When the server cannot be reached, the window shows only the shell's own "cannot connect" page (`dist/`); the
shell holds no business interface.

## Layout

```text
templates/desktop/
├── check-no-ipc.mjs          static check that no business IPC exists (node, no dependencies)
├── dist/                     the shell's only pages: "starting" and "cannot connect"
│   ├── index.html            no inline script, no inline style; CSP allows only 'self'
│   ├── status.js             reads the error reason from the address bar parameters and fills it in
│   └── style.css
└── src-tauri/                its own Cargo workspace, not part of the application's workspace
    ├── Cargo.toml
    ├── tauri.conf.json       product name, identifier, CSP, icons, bundling
    ├── build.rs
    ├── capabilities/         just one, which grants no permission at all
    ├── desktop.example.toml  example configuration
    ├── icons/                placeholder icons; replace them with yours
    └── src/
        ├── main.rs           window and lifecycle, --smoke
        ├── config.rs         desktop.toml and environment variables
        └── local.rs          local mode: child process, readiness, launch link
```

## Get it running

Needs Rust >= 1.97. Linux also needs system packages such as webkit2gtk-4.1 (see the Prerequisites in the
Tauri documentation).

```sh
cd templates/desktop/src-tauri
cargo build

# local mode, pointing at an application binary that is already built
cat > target/debug/desktop.toml <<'EOF'
mode = "local"
[local]
program = "../../../../../target/release/harnix"
EOF
./target/debug/harnix-desktop
```

`--smoke` opens no window; it walks through what the window would do and exits: start the child process, wait
for it to be ready, get the launch link, follow it the way the window does (the link plants a cookie, the page
is fetched with the cookie, refused without it, and the same link is refused the second time), then let the
child process exit cleanly. The exit code is 0 when everything passes. Where no window can be seen (CI,
remote machines), rely on it:

```sh
HARNIX_DESKTOP_PROGRAM=/path/to/myapp ./target/debug/harnix-desktop --smoke
```

## Local mode

The shell starts the application with `--host 127.0.0.1 --port <port> --launch-link`, plus the configured
`--profile` and `args`. When no port is configured, a free one is picked each time, so two copies do not
collide. The child process's working directory is the user's home directory (when launched from the desktop
the shell itself is in `/`, and the engine records the project data directory `.harnix/` under the working
directory, `.<product_id>/` for a branded application), so relative paths in `args` are relative to the home
directory; `program` and `profile` have already been turned into absolute paths before they are handed to the
child process.

**How the window is admitted.** The child process runs with `--launch-link`, so the page carries no token.
The shell reads the `token` file from the application's state directory (readable only by its owner), uses
it to `POST /auth/link` for a one-time link, and has the window open that link; the link plants an
`HttpOnly`, `SameSite=Strict` session cookie and redirects to the interface, after which the WebSocket is
admitted on that cookie, with the Origin check unchanged (same origin). This route is chosen over reading the
`open → …` line the application prints because:

- `POST /auth/link` is the interface the application provides for programs (JSON, versioned together with the
  server), while the console line is written for people;
- it doubles as the readiness check: it answers 200 only when the service is up and the token on disk belongs
  to this run;
- the token passes through just one file and one loopback request, **not through Tauri IPC**, and the window
  sees only a link that is void once used.

The state directory is found by the application's own rules: `HARNIX_STATE_DIR`, otherwise
`~/.<product_id>`, where `product_id` is the profile's `[brand] product_id`, or `harnix` if there is none.
The child process inherits the shell's environment variables, so both sides read the same one.

**The shell as a client of its own child process.** What the shell does for itself (system notifications, the
Dock badge, a project chosen in a native dialog) goes through the same child process, calling methods and
receiving events with Harnix's lightweight client `harnix-client` (referenced by path in `Cargo.toml`; when an
application copies this over, change it to its own `harnix/crates/client`): `Started::client()` reads the
token and handshakes (the protocol version is compiled in with `harnix-client`; you do not copy a constant),
after which there is `call(method, params)`, `call_within` (a longer wait for slow methods), and
`events(Face::Host, idle)` to read host events frame by frame (topics, instance changes). All of it is plain
HTTP on loopback, not through Tauri IPC, and the page side is unchanged. The launch link (`mint`) goes through
it too.

**Lifecycle.** Closing the window, Cmd-Q, and the shell receiving SIGINT/SIGTERM/SIGHUP all lead to the same
exit point: first send SIGINT to the child process (on receiving it Harnix stops the modules in reverse order,
shuts down the hub and clears the upload directory), and force it to end if it has not exited within 5
seconds. When the child process exits on its own, the window switches to the "cannot connect" page and states
the exit status.

## Remote mode

```toml
mode = "remote"
[remote]
url = "https://build-box.local:4317/"
```

- Only `https://` is accepted (loopback addresses excepted): Harnix will not listen on anything other than
  loopback without TLS.
- The server's profile must write its public Origin into `[transport] extra_origins` (for example
  `"https://build-box.local:4317"`); otherwise the page's connection is refused because its Origin is not on
  the allowlist.
- Device pairing is done in the web interface on first open; the shell takes no part.
- The certificate must be trusted by the system (add a self-signed certificate to the system keychain /
  certificate store); the webview offers no "proceed anyway" button.
- Before opening, the shell tries a TCP connection just once, and shows the "cannot connect" page if that
  fails; TLS and pairing errors are reported by the page itself.

## Configuration

`desktop.toml`, searched in order, stopping at the first one found:

1. the file named by `HARNIX_DESKTOP_CONFIG` (it must exist);
2. `desktop.toml` in the directory named after the application identifier under the user's configuration
   directory (on macOS `~/Library/Application Support/<identifier>/`, on Linux `~/.config/<identifier>/`, on
   Windows `%APPDATA%\<identifier>\`), written by the user;
3. `desktop.toml` next to the executable, shipped with the application;
4. none of them: local mode, using the bundled sidecar.

| Key | Environment variable | Description |
|---|---|---|
| `mode` | `HARNIX_DESKTOP_MODE` | `local` (default) or `remote` |
| `[local] program` | `HARNIX_DESKTOP_PROGRAM` | the application binary; if absent, the sidecar next to the executable |
| `[local] profile` | `HARNIX_DESKTOP_PROFILE` | passed to the application as `--profile` |
| `[local] args` | — | arguments appended as they are; do not write `--host`, `--port` or `--launch-link` again |
| `[local] port` | `HARNIX_DESKTOP_PORT` | a fixed port; if absent a free one is picked each time |
| `[remote] url` | `HARNIX_DESKTOP_URL` | the address of the remote Harnix |

Relative paths in the file are relative to the file's directory; relative paths in environment variables are
relative to the current directory. A misspelt key is an error outright and does not silently fail to take
effect. For a complete example see `src-tauri/desktop.example.toml`.

## Making it your application

**Renaming.** Change these places together:

- `name` in `src-tauri/Cargo.toml` (the executable's name);
- `productName` in `src-tauri/tauri.conf.json` (window title, `.app` name), `identifier` (reverse domain
  name, which also decides the user configuration directory), and `version`;
- `ENV_PREFIX` (the environment variable prefix), `SIDECAR` (the sidecar's name) and `PRODUCT_ID` (the
  application profile's `[brand] product_id`: when the shell passes no `--profile` and the profile is compiled
  into the application binary, the shell uses it to find `~/.<product_id>/token`; left unchanged it looks in
  `~/.harnix` and errors after waiting a full 60 seconds) in `src-tauri/src/config.rs`;
- the `<title>` in `dist/index.html`, and the wording and styles in `dist/`.

**Icons.** Prepare a 1024x1024 PNG and run `cargo tauri icon your.png` in `src-tauri/`
(`cargo install tauri-cli --version '^2'`). It generates a whole set; `bundle.icon` in `tauri.conf.json` uses
only five of them, and the rest can be deleted.

**Bundling the local binary (sidecar).** Put the application binary into `src-tauri/binaries/`, named by
target triple, and declare it in `bundle` in `tauri.conf.json`:

```sh
cargo build --release -p myapp                       # in the application's workspace
triple=$(rustc -vV | sed -n 's/host: //p')
mkdir -p src-tauri/binaries
cp target/release/myapp "src-tauri/binaries/myapp-$triple"
```

```json
"bundle": { "externalBin": ["binaries/myapp"] }
```

Change `SIDECAR` to `"myapp"`. When bundling, Tauri strips the triple suffix and puts it next to the shell's
executable, and the shell looks for it when `program` is not configured. `cargo build` also copies it into
`target/<profile>/`, so it works the same during development. If `externalBin` is declared and the file is
not there, the build fails, which is why the template declares nothing by default and `binaries/` is not in
version control.

```sh
cd src-tauri && cargo tauri build      # .app / .dmg / .msi / .deb / AppImage, by platform
```

**Signing.** macOS: put the developer certificate in `bundle.macOS.signingIdentity`, and for notarization use
the `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID` environment variables; the sidecar is signed together
with the shell. Windows: `bundle.windows.certificateThumbprint` or `signCommand`. For details see the
Distribute section of the Tauri documentation.

**What you may add.** The only Tauri capabilities the design allows are tray, window, notification, updater,
single instance and logging, all used only on the Rust side. Even after adding a plugin, do not grant the
page any permission in `capabilities/`.

## No title bar (macOS)

The window uses `TitleBarStyle::Overlay` + `hidden_title`: there is no separate title bar, and the traffic
lights float at the top left of the page, centred on the 52px top band (at 26px), on one horizontal line with
the button that collapses the left column and the top bar text in the page. The size of the traffic lights
varies with the macOS version (14x14 on macOS 26), while Tauri places them only once, when the window is
built, so the shell first measures the buttons' position with a hidden probe window and then calculates
(`traffic_lights` in `main.rs`); when you change the height of the page's top bar, change `TOP_BAND` with it.

- **How the page knows.** Tauri puts `__TAURI_INTERNALS__` into every page it opens; Harnix's interface sees it
  and, being on a Mac, marks `<html>` with `data-chrome="overlay"`: the top row of the left column makes room
  for the traffic lights, and the button that collapses the left column sits outside the left column, fixed
  to the right of the traffic lights (the same spot whether expanded or collapsed to a narrow rail, and the
  fade-out animation of collapsing does not carry it along); when the left column is collapsed, the main
  area's top bar makes way for it; banners float below the top band. The shell sends nothing into the page.
- **How to drag.** The page marks each column's top bar `data-tauri-drag-region="deep"`: pressing on a blank
  spot drags the window and double-clicking maximizes it; clickable things such as buttons and tabs click as
  usual. The script Tauri injects asks for the window to start dragging on that basis. This is the only
  request the page can make of the shell, and `window-drag.json` grants it just these two. A web page has no
  way to move a native window itself, so this opening cannot be omitted; it only moves the window and does
  not touch the application's data.
- In **remote mode** the page is on another machine at `https://` and not in `remote.urls`, so it cannot
  drag: to drag, add that address to `window-drag.json` (`check-no-ipc.mjs` recognises only loopback; the copy
  in your application must be relaxed accordingly, with the reason stated).
- Windows and Linux keep using the system title bar.

## Rules for business traffic

**Everything in the page goes through its own HTTP/WS.** Specifically:

- there is no `#[tauri::command]`, no call to `invoke_handler`, and `withGlobalTauri` stays `false`;
- no custom protocol is registered to serve the interface, and no local socket is used;
- `capabilities/default.json` grants no permission at all.
- **The only exception belongs to the window itself**: `capabilities/window-drag.json` lets pages in the main
  window (the shell's own page, and `http://127.0.0.1:*` and `http://localhost:*` on loopback) request
  "start dragging the window" and "double-click to maximize", and nothing else. See "No title bar" above.

**The page knows it is in the shell, but cannot reach the shell.** Before each page in the window, the shell
runs an initialization script that defines only one frozen, read-only
`window.__HARNIX_SHELL__ = { kind: "desktop", mode: "local" | "remote", platform }` (`shell_mark` in
`main.rs`): the page uses it to decide whether to draw things that only make sense in the desktop shell (for
example "open with the system program" exists only when `mode = local`, because the files are on this
machine). It is a one-way mark, not a channel: there is no function to call; when the page wants the shell to
do something (open a file, send a notification), it still asks its own service, and the service passes it to
the shell over the link the shell holds as a client (the shell as a client is described under "Local mode"
above and in `harnix-client`).

`check-no-ipc.mjs` checks these, and any occurrence fails (a literal match, comments included; `*.md` is not
checked); capabilities are read as JSON, and any permission other than those two window permissions counts as
a failure, `remote.urls` may only be loopback addresses, and the only window may be `main`:

```sh
node templates/desktop/check-no-ipc.mjs          # this template
node harnix/templates/desktop/check-no-ipc.mjs .  # the copy in your application
```

**Verify it yourself.** Open the Web Inspector and look at Network: there are only `http(s)://…` requests and
`ws(s)://…` connections to the server.

- debug build: right-click in the window → "Inspect Element" (on macOS it is Safari's Web Inspector, on
  Windows Edge DevTools, on Linux the WebKitGTK Inspector);
- release build: temporarily add the `devtools` feature to `tauri` and rebuild.

You can also capture traffic through a proxy: in remote mode, point the system proxy at mitmproxy / Charles
and trust its root certificate; local mode's traffic is on loopback (the system proxy bypasses loopback by
default), so use the Web Inspector, or `tcpdump -i lo0 port <port>` (`lo` on Linux). What you capture should
be all HTTP and WebSocket frames, with no other channel.

## Known limitations

- When the shell is killed hard (SIGKILL, a crash) it has no time to send SIGINT; the application follows it
  out through `--exit-with-stdin`: its stdin is a pipe held by the shell, and the pipe breaks as soon as the
  shell is gone. This path goes through the application's own exit procedure.
- On Windows there is no clean way to send Ctrl-C to a child process without a console, so on closing the
  window the shell waits 5 seconds and then ends the child process directly, and the modules' `stop` does
  not run.
- The state directory lookup rules are copied from the application side (`crates/assembly/src/paths.rs`); when
  that changes, `state_dir` in `local.rs` has to change with it.
