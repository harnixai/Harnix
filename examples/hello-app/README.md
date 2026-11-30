# hello-app

An application on Harnix, laid out and built the way one is (docs/harnix-ext.md §3): `harnix/` beside it
(here, a link to this checkout), its own Cargo workspace, its own interface modules.

| space | interface (`ui/`) | backend (`app/`) | Agent |
|---|---|---|---|
| `greeter` | a right-column tab and a HOME card | the `greeter` extension: `greeter.greet`, `greeter.phrase`, the `greeter.greeted` topic, the space's default instance | an in-process instance built from the extension's template, the first time the space needs one, with the extension's Agix plugin (`agent/`) in it |
| `notes` | a space | — | the `main` instance |

HOME and the session space come with Harnix.

## The greeter: one extension, three parts

| part | where | what it is |
|---|---|---|
| B, backend | `app/src/main.rs`, `Greeter` | methods, topics, its own route and WebSocket, an approval card, the space and its instance template |
| A, Agent | `agent/plugin.toml`, `agent/greet.js` | an Agix plugin carried in the binary (`AgentPackage`) and given to the space's instance (`InstanceTemplate::contribute`): the command `greet` (`greet en Ada` through RunExt, or `/greet en Ada` typed in the composer, run without a model call) and the function `phrase`, for the backend only |
| A, engine side | `app/src/main.rs`, `engine_pieces` | what a native extension gives its instance's engine besides the plugin (docs/harnix-ext.md §6.1): a `Tool` that asks first (`GreeterHello`, `Permission::Ask`), a `ToolHook` that refuses a `Bash` call with `rm -rf` in it before the engine checks it, and a `SceneLayer` (`greeter-desk`, the `harnix` scene with a prompt block). Built in this process, in the instance's template (`contribute`), with unit tests beside them |
| C, frontend | `ui/src/index.tsx` | the greeter's tab (its "Ask its plugin" button calls `greeter.phrase`), its HOME card, the cards its entries become |

The calls go one way. The backend calls its plugin (`greeter.phrase` → `engine.plugin.call`,
function `greeter.phrase`, in the open session; the extension is granted `engine.functions` for
it), and the plugin never calls Harnix: it knows what it is given.

```sh
scripts/build.sh            # checks, the interface with ui/ compiled in, then the binary embedding it
target/release/hello-app --profile profiles/hello.toml
```

The build sets three variables (harnix-ext.md §22.5): `HARNIX_UI_MODULES` names `ui/src/index.tsx` for the
shell build, `HARNIX_UI_OUT` puts that build in `target/ui`, and `HARNIX_UI_DIST` makes the binary
embed it instead of Harnix's own interface. A bare `cargo build` builds `app/` alone
(`default-members`).

`tests/live/ui/spaces.spec.ts` and `tests/live/ui/three-parts.spec.ts` drive it.
