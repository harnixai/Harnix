#!/usr/bin/env bash
# Every layer, in one command.
#
#   scripts/check.sh                 # everything that can run here
#   scripts/check.sh --fast          # skip the model and the browser
#   scripts/check.sh --with-remote   # also the pairing/TLS path (see below)
#   scripts/check.sh --only api      # one layer
#
# The layers are ordered cheapest-first, so a mistake that a two-second check
# would have caught does not wait behind a four-minute one.
#
# # Skips are reported, never silent
#
# Three layers need something this machine may not have — a model in `.env`,
# a chromium, a network this listener may be opened on. Each says so and the
# run goes on; what it does not do is quietly report a green that covered less
# than it looks like. A layer that could not run is not a layer that passed.
#
# # `--with-remote` opens a listener on this machine's network
#
# `tests/remote-smoke.mjs` is about a **reachable** backend: on loopback the
# per-process token is the whole story by design, so its rules have nothing to
# gate. Testing it means binding somewhere reachable, briefly, with TLS. That
# is off by default because it is not this script's call to make.
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

FAST=0; WITH_REMOTE=0; ONLY=""
while [ $# -gt 0 ]; do
  case "$1" in
    --fast) FAST=1 ;;
    --with-remote) WITH_REMOTE=1 ;;
    --only) ONLY="${2:-}"; shift ;;
    -h|--help) sed -n '2,26p' "$0" | sed 's|^# \{0,1\}||'; exit 0 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
  shift
done

# A full run from clean builds a few tens of gigabytes. Running out halfway fails some layer
# with a message about something else entirely, so say it here instead. `scripts/prune.sh`
# makes room.
NEED_GB="${HARNIX_CHECK_NEED_GB:-15}"
free_gb=$(( $(df -Pk "$root" | awk 'NR==2 {print $4}') / 1048576 ))
if [ "$free_gb" -lt "$NEED_GB" ]; then
  echo "only ${free_gb} GB free here; a run needs about ${NEED_GB} GB — scripts/prune.sh makes room" >&2
  exit 1
fi
# The template is built as a fresh application, outside this workspace's profiles.
export CARGO_PROFILE_DEV_DEBUG=line-tables-only

# A port the system says is free, asked for when it is needed: a fixed one clashes with another
# checkout's run on the same machine.
free_port() {
  node -e 'const s=require("net").createServer();s.listen(0,"127.0.0.1",()=>{const p=s.address().port;s.close(()=>console.log(p))})'
}

CRATES=(-p harnix -p harnix-cli -p harnix-assembly -p harnix-host -p harnix-instance -p harnix-engine -p harnix-engine-api -p harnix-engine-link -p harnix-authz -p harnix-kernel -p harnix-router
        -p harnix-client -p harnix-contract -p harnix-flow -p harnix-ext-flow -p harnix-hub -p harnix-transport
        -p harnix-testapp -p harnix-pkg-vm -p harnix-pkg -p harnix-pkg-port -p harnix-pkg-host
        -p harnix-carrier-shared -p harnix-carrier-inproc -p harnix-carrier-proc -p harnix-ext-packages -p harnix-supervise -p harnix-pkg-proc -p harnix-ext -p harnix-host-api
        -p harnix-ext-harnix-app -p harnix-ext-settings -p harnix-ext-plugins
        -p harnix-ext-observability -p harnix-ext-devices -p harnix-ext-schedule)

# `harnix` runs packages in its default build, on both carriers (`wasm` and `proc`). The author's
# packing tool and the test application running packages are built in a target directory of their
# own, so the default build is exactly what it was; the LIVE suites find them there
# (tests/live/api/packages-host.ts) and build nothing while `HARNIX_BIN` is set.
PACKAGES_TARGET="$root/target/packages"

scratch="$(mktemp -d)"
backend_pid=""
# `HARNIX_CHECK_LOGS=<dir>` keeps every layer's whole log there: a failure shows only its last
# lines, and CI keeps the rest as an artifact.
cleanup() {
  [ -n "$backend_pid" ] && kill "$backend_pid" 2>/dev/null
  if [ -n "${HARNIX_CHECK_LOGS:-}" ]; then
    mkdir -p "$HARNIX_CHECK_LOGS" && cp "$scratch"/*.log "$HARNIX_CHECK_LOGS"/ 2>/dev/null
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT

# ── reporting ─────────────────────────────────────────────────────────────
results=()
failed=0
bold() { printf '\033[1m%s\033[0m\n' "$1"; }
record() { results+=("$1|$2|$3"); [ "$2" = "FAIL" ] && failed=$((failed + 1)); return 0; }

# The tests Playwright passed on a retry (`retries` in tests/live/playwright.config.ts), from its
# summary: "  N flaky" and then one indented line per test.
flaky_tests() {
  sed 's/\x1b\[[0-9;]*m//g' "$1" | awk '
    /^  [0-9]+ flaky$/ { on = 1; next }
    on && /^    \[/ { sub(/^    /, ""); print; next }
    { on = 0 }'
}
flaky=()

# Run a layer. Its output goes to a file and is shown only when it fails —
# a passing run should say one line, or nobody reads any of them. A test that
# passed only on its retry is not a failure, but it is said, here and in the
# summary: a retry that hides a test going bad is worse than no retry.
layer() {
  local name="$1"; shift
  if [ -n "$ONLY" ] && [ "$ONLY" != "$name" ]; then return 0; fi
  local log="$scratch/$name.log"
  printf '  %-12s ' "$name"
  local started=$SECONDS
  if "$@" > "$log" 2>&1; then
    local took=$((SECONDS - started))
    local shaky; shaky="$(flaky_tests "$log")"
    if [ -n "$shaky" ]; then
      local n; n=$(printf '%s\n' "$shaky" | wc -l | tr -d ' ')
      printf 'ok   (%ss, %s flaky)\n' "$took" "$n"
      printf '%s\n' "$shaky" | sed 's/^/      flaky: /'
      while IFS= read -r t; do flaky+=("$name|$t"); done <<< "$shaky"
      record "$name" "ok" "${took}s, $n flaky"
    else
      printf 'ok   (%ss)\n' "$took"
      record "$name" "ok" "${took}s"
    fi
  else
    printf 'FAIL\n'
    sed 's/^/      | /' "$log" | tail -30
    record "$name" "FAIL" "see above"
  fi
}

skip() {
  local name="$1" why="$2"
  if [ -n "$ONLY" ] && [ "$ONLY" != "$name" ]; then return 0; fi
  printf '  %-12s --   %s\n' "$name" "$why"
  record "$name" "skipped" "$why"
}

# The model environment is the LIVE suites' own (`loadEnv` in ui/packages/testkit/src/env.ts):
# `HARNIX_LIVE_ENV`, else `.env` when it names a model, else `../Agix/.env`; its main provider is
# `HARNIX_LIVE_PRIMARY` (`cc`, Claude's endpoint, unless it says `ds`). The live layer needs the
# main one only. Cases on the second provider (tests/live/api/models.ts) probe it and skip with the
# reason when it is missing or rejected: they never fail this layer, and a green layer does not say
# they ran.
model_env() {
  node --input-type=module -e '
    const { loadEnv } = await import("./ui/packages/testkit/src/env.ts");
    for (const [k, v] of Object.entries(loadEnv())) console.log(`export ${k}=\x27${v.replaceAll("\x27", "\x27\\\x27\x27")}\x27`);'
}
has_model() {
  node --input-type=module -e '
    const { hasModel, loadEnv } = await import("./ui/packages/testkit/src/env.ts");
    process.exit(hasModel(loadEnv()) ? 0 : 1);'
}
has_chromium() { [ -d "$HOME/Library/Caches/ms-playwright" -o -d "$HOME/.cache/ms-playwright" ]; }

# ── the layers ────────────────────────────────────────────────────────────
# The interface first: the binary embeds `ui/dist` and will not build without
# it. The test application is built beside the binary: the module suites run it.
run_build() {
  pnpm install --frozen-lockfile || return 1
  pnpm --filter @harnix/shell build || return 1
  cargo build --release -p harnix-cli -p harnix-testapp || return 1
  cargo build --release -p harnix-pkg --features compile --bin harnix-pack --target-dir "$PACKAGES_TARGET" || return 1
  # What an author starts from builds: `harnix-pack new`, then `build`. Its component's target
  # directory is kept between runs, so only the first is slow.
  local scaffold="$scratch/scaffold"
  "$PACKAGES_TARGET/release/harnix-pack" new "$scaffold" --id example.scaffold || return 1
  mkdir -p "$root/target/scaffold" && ln -s "$root/target/scaffold" "$scaffold/component/target" || return 1
  # Fetched with the network first: the offline build then needs a warm registry cache, which a
  # clean machine (CI) does not have.
  cargo fetch --manifest-path "$scaffold/component/Cargo.toml" || return 1
  CARGO_NET_OFFLINE=true "$PACKAGES_TARGET/release/harnix-pack" build "$scaffold" || return 1
  # The test application running packages too, on either carrier: the one binary that trusts the
  # mock store the store suites make (tests/live/api/packages-store.ts).
  cargo build --release -p harnix-testapp --features wasm,proc --target-dir "$PACKAGES_TARGET" || return 1
  # The example application, built as an application is — its own workspace,
  # its spaces' interface compiled in. The spaces suites run it.
  cargo fetch --manifest-path examples/hello-app/Cargo.toml || return 1
  examples/hello-app/scripts/build.sh --offline
}
# `harnix-pkg-vm` runs twice: as the product builds it (no compiler; its test there loads what
# the store's compiler produced) and with `compile`, which its component tests need. Nothing
# else enables that feature, so neither run changes what the other crates are built with.
# The same for the application host, whose tests compile the showcase's component and run it
# behind the port carried through JSON (`harnix-pkg-port`'s loopback). The port once more with
# `socket`: the extension wire, carried over a socket pair. The test application once more with
# `proc`: itself re-executed as an extension process, running the showcase behind the wire.
run_rust()    {
  cargo test "${CRATES[@]}" || return 1
  cargo test -p harnix-pkg-port --features socket || return 1
  cargo test -p harnix-pkg-vm --features compile || return 1
  cargo test -p harnix-pkg-host --features compile || return 1
  cargo test -p harnix-testapp --features proc --test ext_proc || return 1
  # The runner-only feature set of the flow library builds on its own.
  cargo check -p harnix-flow --no-default-features --features runner || return 1
  # The flow library copied into a workspace of its own, as another host takes it in.
  scripts/check-flow-copy.sh
}
# `--no-deps` matters: without it `-D warnings` is applied to the Agix
# submodule too, and this script goes red for lints in code this repository
# does not own. Harnix's own crates are held to zero warnings.
run_clippy()  {
  cargo clippy "${CRATES[@]}" --all-targets --no-deps -- -D warnings || return 1
  cargo clippy -p harnix-pkg-vm -p harnix-pkg -p harnix-pkg-host -p harnix-carrier-inproc -p harnix-pkg-port --all-targets \
    --features harnix-pkg-vm/compile,harnix-pkg/compile,harnix-pkg-host/compile,harnix-carrier-inproc/compile,harnix-pkg-port/socket --no-deps -- -D warnings || return 1
  cargo clippy -p harnix-testapp --all-targets --features proc --no-deps -- -D warnings
}

run_offline() {
  # No backend, no model, no browser: the checks that should never be the
  # slow ones.
  for t in crate-metadata app-scripts style-lint readme-pairing recordings ui-layering xforge-example; do
    echo "── $t ──"
    node "tests/$t.mjs" || return 1
  done
  # The desktop shell template carries no IPC: business traffic is the page's own HTTP/WS.
  echo "── desktop-no-ipc ──"
  node templates/desktop/check-no-ipc.mjs || return 1
  # Everything an app renames in it is a named constant its README lists.
  echo "── desktop-rename ──"
  node templates/desktop/check-rename.mjs || return 1
}

# The front-end packages, without a backend: types, unit tests, the protocol
# declarations against the Rust they are generated from, and the coverage
# table against the tests' own tags.
run_frontend() {
  [ -d node_modules ] || pnpm install --frozen-lockfile || return 1
  echo "── typecheck ──"; pnpm -r --if-present run typecheck || return 1
  echo "── unit ──";      pnpm -r --if-present run test || return 1
  # The committed declarations against the Rust they are generated from: the test compares
  # instead of writing, and names the files that differ.
  echo "── protocol types ──"
  HARNIX_TS_CHECK=1 cargo test -q -p harnix --features ts --test ts_export || return 1
  echo "── coverage table ──"; node tests/live/coverage.mjs --check || return 1
  echo "── app ui vendored ──"; node tests/app-ui-vendored.mjs || return 1
}

# `templates/app`, copied out and built offline as a fresh application would
# be. Its own target directory, kept between runs, so only the first is slow.
run_template() { HARNIX_TEMPLATE_TARGET="$root/target/template" node tests/app-template.mjs; }

# The LIVE suites (tests/live, Playwright Test). The binary was built by the
# first layer; `HARNIX_BIN` stops each run from asking cargo again.
live() { HARNIX_BIN="$root/target/release/harnix" node tests/live/run.mjs "$@"; }

# No flag is the replayed mode. `--no-model` is a third thing — neither a
# provider nor a fixture — under which four suites skip themselves, so a run
# that used it looked like the deterministic one and covered a good deal less.
# The recordings made against a real model replay strictly in it
# (api/strict-replay.spec.ts, `@strict`): the rest replay by position, and a
# request that no longer matches one of those fails there.
# The package suites once more with each package in a process of its own (`--carrier process`,
# in its sandbox), on one topology: what the carrier changes is behind the product, not on the
# client's wire, which the two runs above cover.
run_api() {
  for topology in single_duplex split_streams; do
    echo "── replayed · $topology ──"
    HARNIX_COVERAGE_GATE=1 live --project api --topology "$topology" || return 1
  done
  echo "── replayed · single_duplex · process carrier ──"
  live --project api --carrier process --topology single_duplex || return 1
}

run_live() {
  for topology in single_duplex split_streams; do
    echo "── live · $topology ──"
    live --project api --live --topology "$topology" || return 1
  done
}

# The interface in chromium, once per topology: the backend offers only the
# one under test, so the page has to get there by itself.
run_browser() {
  for topology in single_duplex split_streams; do
    echo "── interface · $topology ──"
    live --project ui --topology "$topology" || return 1
  done
  echo "── interface · single_duplex · process carrier ──"
  live --project ui --carrier process --topology single_duplex || return 1
}

# A backend for the test that needs an external one: both topologies, so the
# two can be compared answer for answer.
start_backend() {
  cat > "$scratch/profile.toml" <<EOF
[transport]
topologies = ["single_duplex", "split_streams"]
host = "127.0.0.1"
port = $PORT_UI
EOF
  eval "$(model_env)"
  HARNIX_STATE_DIR="$scratch/state" target/release/harnix --profile "$scratch/profile.toml" --scenes harnix \
    --ui-dir ui/dist --engine-dir "$scratch/engine" --data-dir "$scratch/projects" \
    > "$scratch/backend.log" 2>&1 &
  backend_pid=$!
  for _ in $(seq 200); do
    curl -sf --noproxy '*' "http://127.0.0.1:$PORT_UI/" >/dev/null && return 0
    sleep 0.25
  done
  echo "the backend did not start"; cat "$scratch/backend.log"; return 1
}

run_interface() {
  PORT_UI="$(free_port)"
  start_backend || return 1
  local token; token="$(cat "$scratch/state/token")"
  echo "── topology-parity ──"; node tests/topology-parity.mjs "$PORT_UI" "$token" || return 1
  kill "$backend_pid" 2>/dev/null; backend_pid=""
}

run_remote() {
  PORT_TLS="$(free_port)"
  # Bound to 0.0.0.0 rather than an interface address: the test connects to
  # 127.0.0.1, and admission has to see a non-loopback bind. Both are true of
  # `0.0.0.0`, and nothing else satisfies them at once.
  openssl req -x509 -newkey rsa:2048 -nodes -days 1 \
    -keyout "$scratch/key.pem" -out "$scratch/cert.pem" \
    -subj "/CN=127.0.0.1" -addext "subjectAltName=IP:127.0.0.1" 2>/dev/null || return 1
  cat > "$scratch/remote.toml" <<EOF
[transport]
topologies = ["single_duplex", "split_streams"]
host = "0.0.0.0"
port = $PORT_TLS
EOF
  eval "$(model_env)"
  HARNIX_STATE_DIR="$scratch/remote-state" target/release/harnix --profile "$scratch/remote.toml" \
    --tls-cert "$scratch/cert.pem" --tls-key "$scratch/key.pem" \
    --ui-dir ui/dist --engine-dir "$scratch/remote-engine" --data-dir "$scratch/remote-projects" \
    > "$scratch/remote.log" 2>&1 &
  backend_pid=$!
  for _ in $(seq 200); do
    curl -skf "https://127.0.0.1:$PORT_TLS/" >/dev/null && break
    sleep 0.25
  done
  # A reachable listener prints a one-time pairing code at startup: the only
  # thing that breaks the circle of "pairing is a method and methods need
  # admission".
  local code token
  code="$(grep -oE 'pairing code → [A-Z0-9]+' "$scratch/remote.log" | sed 's/.*→ //')"
  token="$(cat "$scratch/remote-state/token")"
  [ -n "$code" ] || { echo "no pairing code was printed"; cat "$scratch/remote.log"; return 1; }
  NODE_TLS_REJECT_UNAUTHORIZED=0 node tests/remote-smoke.mjs "$PORT_TLS" "$token" "$code" || return 1
  kill "$backend_pid" 2>/dev/null; backend_pid=""
}

# The budget measures latency and memory, so it goes last and alone —
# anything else running makes p99 a measurement of the other thing.
run_budget() { node tests/budget.mjs; }

# ── run ───────────────────────────────────────────────────────────────────
bold "Harnix — every layer"
echo

layer build  run_build
layer rust   run_rust
layer clippy run_clippy
layer offline run_offline
layer frontend run_frontend
layer api    run_api

if [ "$FAST" = 1 ]; then
  skip template "--fast"
  skip live "--fast"
  skip browser "--fast"
  skip interface "--fast"
elif ! has_model; then
  layer template run_template
  skip live "no key for the main model (HARNIX_LIVE_PRIMARY) in .env or ../Agix/.env"
  skip interface "needs a model — see above"
  if has_chromium; then layer browser run_browser; else skip browser "no chromium — pnpm install:browser"; fi
else
  layer template run_template
  layer live run_live
  if has_chromium; then layer browser run_browser; else skip browser "no chromium — pnpm install:browser"; fi
  layer interface run_interface
fi

if [ "$WITH_REMOTE" = 1 ]; then
  if has_model; then layer remote run_remote; else skip remote "needs a model to start a backend"; fi
else
  skip remote "not asked for — pass --with-remote (opens a listener on this network)"
fi

layer budget run_budget

# ── summary ───────────────────────────────────────────────────────────────
echo
bold "summary"
for row in "${results[@]}"; do
  IFS='|' read -r name status detail <<< "$row"
  case "$status" in
    ok)      printf '  \033[32m%-12s ok\033[0m   %s\n' "$name" "$detail" ;;
    FAIL)    printf '  \033[31m%-12s FAIL\033[0m %s\n' "$name" "$detail" ;;
    skipped) printf '  \033[33m%-12s --\033[0m   %s\n' "$name" "$detail" ;;
  esac
done
if [ "${#flaky[@]}" -gt 0 ]; then
  echo
  bold "flaky — passed on a retry; not failures, but look at them"
  for row in "${flaky[@]}"; do printf '  %-12s %s\n' "${row%%|*}" "${row#*|}"; done
fi
echo
if [ "$failed" -gt 0 ]; then
  bold "$failed layer(s) failed"
  exit 1
fi
skipped=$(printf '%s\n' "${results[@]}" | grep -c '|skipped|')
if [ "$skipped" -gt 0 ]; then
  bold "all $((${#results[@]} - skipped)) layer(s) that ran passed; $skipped did not run"
else
  bold "all ${#results[@]} layer(s) passed"
fi
