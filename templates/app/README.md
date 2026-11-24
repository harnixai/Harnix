# An application on Harnix

```sh
cp -R harnix/templates/app <your-app> && cd <your-app> && git init
git submodule add https://github.com/harnixai/Harnix.git harnix
git submodule update --init --recursive        # Harnix brings everything it is built on
node harnix/scripts/sync-app-deps.mjs .       # writes the [workspace.dependencies] block
node harnix/scripts/check-pins.mjs .
scripts/build.sh
./target/release/myapp --profile profiles/myapp.toml
```

`harnix/` is the only submodule the application carries. A problem or a missing capability
is a Harnix issue, whatever layer it turns out to live in.

Rename `myapp` (in `app/Cargo.toml`, `app/src/main.rs`, `profiles/`,
`scripts/build.sh`, `spaces/hello/ui/`) — `node harnix/scripts/new-app.mjs <name> <dir>` does it for
you — then add your first extension: see `harnix/docs/harnix-ext.md`.

`spaces/hello/ui/` is a starter space: an interface package whose `src/index.tsx` registers one
space (its centre the conversation, one right-column tab). `scripts/build.sh` compiles every
`spaces/<x>/ui/src/index.tsx` into the shell, after installing the application's own pnpm workspace
(`pnpm-workspace.yaml`, `spaces/*/ui`; `@harnix/react` comes in with `link:` from `harnix/`). With
no backend its sessions run on the `main` instance; rename it, or give it a backend extension
beside it (`spaces/<x>/backend/`), declare the space there and add the extension in
`app/src/main.rs`.

A bare `cargo build` or `cargo test` builds `app/` alone (`default-members`), not Harnix's crates.

The profile's `[brand]` is your product's names: `product_id` names its state directory
(`~/.myapp`) and its directory in each project (`.myapp/`, where the engine's project settings and
your extensions' project data go), and `name` is what the engine calls itself. Both can be set apart
(`project_dir`, `product_name`); one the engine cannot take stops the start, naming the key
(`harnix/docs/harnix-ext.md` §18).
