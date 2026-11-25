/**
 * @harnix/devtools — the devtools extension's interface, there only when the profile says
 * `[dev] devtools = true` (the extension is not registered otherwise, so neither is this). One
 * space at the bottom of the left column, which reaches across every other: under the space list,
 * its four panes and every session to choose one from; in the centre, the pane in front.
 *
 * - Raw frames: the chosen session's frames as the hub sends them, filtered by turn.
 * - Agix plugins: the engine's plugin functions, one called once with an input typed here, and what
 *   the engine says of the chosen session (its scripts, its plugins' health, what it spent, its
 *   tasks).
 * - Rerun a call: one of the chosen session's recorded calls, its system blocks replaced or taken
 *   out and messages dropped, sent again to a real provider, the new answer beside the recorded one.
 *   The trajectory's inspector hands a call over (`host.navigate.open` with `{ rerun }`).
 * - Turn records: every turn's and task's record as it settles, pushed.
 */

import { t, useT, type HostApi, type Registry } from "@harnix/react";

import { FramesPane } from "./frames.tsx";
import { rerunTarget } from "./model.ts";
import { PluginsPane } from "./plugins.tsx";
import { RerunPane } from "./rerun.tsx";
import { DevtoolsSidebar, SPACE, useSnapshot } from "./sidebar.tsx";
import { DevtoolsStore } from "./store.ts";
import { TurnsPane } from "./turns.tsx";
import "./devtools.css";

export { SPACE } from "./sidebar.tsx";
export { DevtoolsStore, PANES, type Pane, type PickedCall } from "./store.ts";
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
      // A recorded call handed over to be sent again: `{ rerun: { instance, session_id, index, generation? } }`.
      accept: (selection: unknown) => {
        const target = rerunTarget(selection);
        if (target) store.rerun(target);
      },
    },
    extension,
  );
}

function Devtools({ host, store }: { host: HostApi; store: DevtoolsStore }) {
  const tr = useT();
  const { pane, session, call } = useSnapshot(store);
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
      {pane === "rerun" ? <RerunPane host={host} store={store} session={session} call={call} /> : null}
      {pane === "turns" ? <TurnsPane host={host} session={session} /> : null}
    </div>
  );
}
