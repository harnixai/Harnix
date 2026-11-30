# Contributing to Harnix

Thanks for looking. Harnix is a developer preview; the interface still changes between releases, so for anything larger than
a fix please open an issue first and agree on the shape.

## Build and check

```sh
git clone --recurse-submodules https://github.com/harnixai/Harnix.git
cd Harnix
cargo build --release -p harnix-cli     # not a bare `cargo build`: it would build the whole workspace and Agix
scripts/check.sh --fast                 # every layer this machine can run, without the model and the browser
scripts/check.sh                        # everything, including the LIVE suites (they need a model in ../Agix/.env)
```

`scripts/check.sh` runs the layers cheapest-first and says so when one could not run on your machine; a layer that was skipped
did not pass. Do not run `cargo test --workspace`: it would also run the absorbed Agix crates, whose tests belong in Agix.
The submodule `agix/` is pinned to a tagged Agix release; do not move it in a pull request.

## What goes in a pull request

- One change per pull request, with a test that fails without it. Bugs get the failing test first.
- Documentation that the change makes wrong is changed in the same pull request. `docs/` holds architecture and
  extension-development documents only (see `CLAUDE.md`); plans, progress notes and design records do not go in the repository.
- A change to `README.md` goes to `docs/README.zh-CN.md` too (and the other way round), then
  `node tests/readme-pairing.mjs --write`.
- Comments say one line of why, or point to a document section (`concept §3.2`, `harnix-ext.md §17.6`). They do not cite
  review rounds or planning documents; `node tests/style-lint.mjs` rejects those.
- Commit messages are one paragraph in English saying what changed and why; see `git log` for the shape.
- Do not change a crate's `version`: releases are cut by the maintainers (`scripts/set-version.sh`).

## Issues

Bugs and questions go to <https://github.com/harnixai/Harnix/issues>; use the templates. Requirements from a project built on
Harnix are one issue each, titled `<project>-NN: title` and labelled with the project (`docs/issues/README.md` maps those
numbers to the code). Security problems do not go in issues: see [SECURITY.md](SECURITY.md).

## Conduct

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md). By contributing you agree that your contribution is
licensed under Apache-2.0, as the rest of the project.
