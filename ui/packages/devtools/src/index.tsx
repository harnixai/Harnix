/**
 * @harnix/devtools — the devtools extension's interface, there only when the profile says
 * `[dev] devtools = true` (the extension is not registered otherwise, so neither is this). One
 * space at the bottom of the left column, which reaches across every other: under the space list,
 * its three panes and every session to choose one from; in the centre, the pane in front.
 *
 * - Raw frames: the chosen session's frames as the hub sends them, filtered by turn.
 * - Agix plugins: the engine's plugin functions, one called once with an input typed here, and what
 *   the engine says of the chosen session (its scripts, its plugins' health, what it spent, its
 *   tasks).
 * - Turn records: every turn's and task's record as it settles, pushed.
 *
 * A call that edits a recorded call and sends it again belongs here too, once the engine can.
 */

import { t, useT, type HostApi, type Registry } from "@harnix/react";

import { FramesPane } from "./frames.tsx";
import { PluginsPane } from "./plugins.tsx";
import { DevtoolsSidebar, SPACE, useSnapshot } from "./sidebar.tsx";
import { DevtoolsStore } from "./store.ts";
import { TurnsPane } from "./turns.tsx";
import "./devtools.css";

export { SPACE } from "./sidebar.tsx";
export { DevtoolsStore, PANES, type Pane } from "./store.ts";
export * from "./model.ts";

/** The backend extension this is the interface of. */
export const extension = "devtools";

export function register(r: Registry, host: HostApi): void {
  const store = new DevtoolsStore();
  r.register(
    "space",
    {
      id: SPACE,
      icon: "terminal",
      order: 95,
      // The developer's, not one of the product's surfaces.
      place: "bottom",
      title: () => t("devtools.space"),
      conversation: { subtitle: () => t("devtools.subtitle"), newSession: false },
      center: { mode: "hidden", overview: () => <Devtools host={host} store={store} /> },
      sidebar: { render: () => <DevtoolsSidebar host={host} store={store} /> },
      store: { subscribe: store.subscribe, getSnapshot: store.getSnapshot },
    },
    extension,
  );
}

function Devtools({ host, store }: { host: HostApi; store: DevtoolsStore }) {
  const tr = useT();
  const { pane, session } = useSnapshot(store);
  return (
    <div className="hx-dev" data-testid="devtools" data-pane={pane}>
      <header className="hx-dev-head">
        <h2>{tr(`devtools.pane.${pane}`)}</h2>
        <span className="hx-dev-faint" data-testid="devtools-chosen">
          {session ? `${session.instance}/${session.sessionId}` : tr("devtools.noneChosen")}
        </span>
        {session ? (
          <button type="button" className="btn sm ghost" onClick={() => store.choose(null)}>
            {tr("devtools.unchoose")}
          </button>
        ) : null}
      </header>
      <div className="hx-dev-faint">{tr(`devtools.about.${pane}`)}</div>
      {pane === "frames" ? <FramesPane host={host} session={session} /> : null}
      {pane === "plugins" ? <PluginsPane host={host} session={session} /> : null}
      {pane === "turns" ? <TurnsPane host={host} session={session} /> : null}
    </div>
  );
}
