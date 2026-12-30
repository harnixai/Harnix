# LIVE tests

Playwright Test against the real `harnix` binary: `api/` drives the backend
through its own protocol, `ui/` drives the interface in chromium.

```sh
pnpm live                       # both, model calls replayed
pnpm live --matrix api          # both topologies, then process packages, with API coverage checks on full runs
pnpm live --matrix inbox        # background items and two-window SPACE navigation, API then Chromium, four pairs each
pnpm live --matrix sidecar      # macOS callbacks, helper lifecycle and Flow under both permission modes
pnpm live --matrix browser      # the same replay matrix in Chromium
pnpm live --matrix flash        # Agix capabilities, structured output and Flash subagents on both transports
pnpm live --codex               # standalone structured reply via authenticated codex exec
pnpm live --matrix live         # both API topologies against the configured model
pnpm live --project api --live  # the API suites against the main model (below)
```

The browser matrix checks Chromium startup before running the suites.
For DeepSeek, use a private `.env/deepseek.env` (mode 600) with `HARNIX_LIVE_PRIMARY=ds`,
`ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic`, and
`ANTHROPIC_MODEL=deepseek-flash`. All model aliases must use Flash too.

The model's credentials come from `.env` in this checkout, else `../Agix/.env` beside it (the
engine's own LIVE tier's, same variables), or the file or directory `HARNIX_LIVE_ENV` names. The main provider,
the one a live run's engine defaults to and recordings are made with, is `HARNIX_LIVE_PRIMARY`:
`cc` (Claude's endpoint, `CLAUDE_*`; the default) or `ds` (DeepSeek, `ANTHROPIC_*`); the other is
the second provider of the multi-model cases (`api/models.ts`). `loadEnv` in
`ui/packages/testkit/src/env.ts` does this, for the suites and for `scripts/check.sh` alike.

How to run, write, record and read the coverage table: [docs/testing.md](../../docs/testing.md).
