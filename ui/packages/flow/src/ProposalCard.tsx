/**
 * A session's proposal: `flow_propose` records it on the run (`RunRecord.proposals`)
 * and writes an entry under `<module>` with `event: "proposal"` into the conversation; nothing
 * happens until a person takes it.
 *
 * An entry with the proposal's `id` reads its state from the run's record, so after a reload — or
 * from another page — it says what became of it: 接受 is `proposal.accept {run, id}` (the module
 * does the rework or the cancel and marks it accepted), 不采纳 is `proposal.dismiss {run, id}`,
 * recorded for every page.
 *
 * An older entry, written before the run kept proposals, has no id: it is shown read only, with
 * whether it was accepted (`proposal_handled` in the session, read back with `proposal`).
 */

import { useEffect, useState } from "react";
import { useHost, useT, Button } from "@harnix/react";

import { errorText, useRunView } from "./hooks";
import { methodName } from "./model";
import type { Proposal, ProposalHandled } from "./types";

export interface ProposalCardProps {
  /** The entry's id. */
  id: string;
  proposal: Proposal;
  module?: string;
}

type CardState = "open" | "busy" | "accepted" | "dismissed";

export function ProposalCard({ id, proposal, module = "flow" }: ProposalCardProps) {
  return proposal.id ? <RecordedCard entry={id} pid={proposal.id} proposal={proposal} module={module} /> : <EntryCard id={id} proposal={proposal} module={module} />;
}

/** A proposal the run records: its state is the record's. */
function RecordedCard({ entry, pid, proposal, module }: { entry: string; pid: string; proposal: Proposal; module: string }) {
  const nest = useHost();
  const view = useRunView(module, proposal.run);
  const rec = view?.record.proposals?.find((p) => p.id === pid) ?? null;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const state: CardState = busy ? "busy" : rec?.status === "accepted" ? "accepted" : rec?.status === "dismissed" ? "dismissed" : "open";
  const decide = async (how: "proposal.accept" | "proposal.dismiss") => {
    setBusy(true);
    setError(null);
    try {
      await nest.call(methodName(module, how), { run: proposal.run, id: pid });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  // A run over can no longer act on it.
  const active = !view || view.record.status === "active";
  return <Card entry={entry} proposal={proposal} state={state} error={error} canAccept={active && (proposal.kind === "cancel" || !!proposal.to)} onAccept={() => void decide("proposal.accept")} onDismiss={() => void decide("proposal.dismiss")} />;
}

/** An older entry with no id, from before the run kept its proposals: read only, with whether it was accepted as the session recorded it. */
function EntryCard({ id, proposal, module }: { id: string; proposal: Proposal; module: string }) {
  const nest = useHost();
  const [accepted, setAccepted] = useState(false);
  const ref = proposal.session ? { instance: proposal.session.instance, session_id: proposal.session.session_id, entry: id } : null;
  const refKey = ref ? JSON.stringify(ref) : null;
  useEffect(() => {
    if (!refKey) return undefined;
    let live = true;
    nest
      .call<{ handled?: ProposalHandled | null }>(methodName(module, "proposal"), JSON.parse(refKey))
      .then((v) => live && v?.handled && setAccepted(true))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [nest, module, refKey]);
  return <Card entry={id} proposal={proposal} state={accepted ? "accepted" : "open"} error={null} canAccept={false} readOnly onAccept={() => {}} onDismiss={() => {}} />;
}

function Card({
  entry,
  proposal,
  state,
  error,
  canAccept,
  readOnly = false,
  onAccept,
  onDismiss,
}: {
  entry: string;
  proposal: Proposal;
  state: CardState;
  error: string | null;
  canAccept: boolean;
  /** An older card: it says what it proposed and what became of it, and offers nothing. */
  readOnly?: boolean;
  onAccept(): void;
  onDismiss(): void;
}) {
  const t = useT();
  return (
    <div className="hx-blk hx-flow-proposal" data-testid="flow-proposal" data-reveal={entry} data-kind={proposal.kind} data-state={state} data-proposal={proposal.id ?? undefined}>
      <div className="hx-flow-proposal-head">
        {proposal.kind === "rework"
          ? t("flowui.proposal.rework", { station: proposal.station, to: proposal.to ?? "?", run: proposal.run })
          : t("flowui.proposal.cancel", { station: proposal.station, run: proposal.run })}
      </div>
      {proposal.reason ? <div className="hx-flow-proposal-reason">{proposal.reason}</div> : null}
      {state === "accepted" ? (
        <div className="hx-flow-tone-ok" data-testid="flow-proposal-accepted">
          {t("flowui.proposal.accepted")}
        </div>
      ) : state === "dismissed" ? (
        <div className="hx-flow-faint" data-testid="flow-proposal-dismissed">
          {t("flowui.proposal.dismissed")}
        </div>
      ) : readOnly ? (
        <div className="hx-flow-faint" data-testid="flow-proposal-legacy">
          {t("flowui.proposal.legacy")}
        </div>
      ) : (
        <div className="hx-flow-actions">
          <Button variant="primary" size="sm" data-testid="flow-proposal-accept" disabled={state === "busy" || !canAccept} onClick={onAccept}>
            {t("flowui.proposal.accept")}
          </Button>
          <Button variant="ghost" size="sm" data-testid="flow-proposal-dismiss" disabled={state === "busy"} onClick={onDismiss}>
            {t("flowui.proposal.dismiss")}
          </Button>
        </div>
      )}
      {error ? (
        <div className="hx-flow-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}
