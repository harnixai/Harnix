/**
 * A gate's verdict in full, as the run record keeps it with its conclusion (guide `gates`): the
 * findings (severity, rule, where, what), the evidence it read (path, digest, size), its metrics
 * and its facts, and how an exit's `when` came out. Shared by the station panel's lists — its
 * unmet conditions, its condition results, a task's `task_exit` checks, what a rework was sent back
 * for — and drawn the same in each.
 *
 *   CheckList    the checks on a line each, each opening on its details
 *   CheckDetails one check's findings, evidence, metrics, facts and `when`
 *   WhenNote     an exit's `when`: required, not required or not known yet, and why
 */

import { useT } from "@harnix/react";

import { FINDINGS_SHOWN, checkMark, checkTone, findingCounts, findingPlace, formatBytes, hasVerdictDetails, keyValues, pretty, whenState } from "./model";
import type { CheckRec, Finding, WhenRec } from "./types";

/** A check's detail in a line: a long one cut. */
function clipped(v: unknown): string {
  const text = typeof v === "string" ? v : JSON.stringify(v);
  return text && text.length > 160 ? `${text.slice(0, 159)}…` : (text ?? "");
}

/** How many findings of each severity, as chips; nothing for none. */
export function FindingCounts({ check }: { check: Pick<CheckRec, "findings"> }) {
  const t = useT();
  const n = findingCounts(check);
  if (!n.error && !n.warn) return null;
  return (
    <span className="hx-flow-finding-counts" data-testid="flow-finding-counts" data-errors={n.error} data-warnings={n.warn}>
      {n.error ? <span className="hx-flow-chip hx-flow-tone-error">{t("flowui.check.errors", { n: n.error })}</span> : null}
      {n.warn ? <span className="hx-flow-chip hx-flow-tone-warn">{t("flowui.check.warnings", { n: n.warn })}</span> : null}
    </span>
  );
}

/** An exit's `when`: required, not required, or not known yet — with what said so. */
export function WhenNote({ when }: { when: WhenRec }) {
  const t = useT();
  const state = whenState(when)!;
  return (
    <span className={`hx-flow-when hx-flow-tone-${state === "required" ? "warn" : "muted"}`} data-testid="flow-when" data-when={state} title={when.value !== undefined ? pretty(when.value) : undefined}>
      {t("flowui.when." + state)}
      {when.why ? <span className="hx-flow-faint"> {t("flowui.when.why", { why: when.why })}</span> : null}
    </span>
  );
}

function FindingRow({ f }: { f: Finding }) {
  return (
    <tr data-severity={f.severity}>
      <td>
        <span className={`hx-flow-pill hx-flow-tone-${f.severity === "warn" ? "warn" : "error"}`}>{f.severity}</span>
      </td>
      <td>{f.rule ? <code>{f.rule}</code> : null}</td>
      <td>{findingPlace(f) ? <code className="hx-flow-finding-place">{findingPlace(f)}</code> : null}</td>
      <td className="hx-flow-finding-message">{f.message}</td>
    </tr>
  );
}

/** One check's findings (the first ten, the rest folded), evidence, metrics, facts and `when`. */
export function CheckDetails({ check }: { check: CheckRec }) {
  const t = useT();
  const findings = check.findings ?? [];
  const head = findings.slice(0, FINDINGS_SHOWN);
  const rest = findings.slice(FINDINGS_SHOWN);
  const metrics = keyValues(check.metrics);
  const facts = keyValues(check.facts);
  const table = (rows: Finding[]) => (
    <table className="hx-flow-table hx-flow-findings">
      <thead>
        <tr>
          <th>{t("flowui.check.severity")}</th>
          <th>{t("flowui.check.rule")}</th>
          <th>{t("flowui.check.where")}</th>
          <th>{t("flowui.check.message")}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((f, i) => (
          <FindingRow key={i} f={f} />
        ))}
      </tbody>
    </table>
  );
  return (
    <div className="hx-flow-verdict" data-testid="flow-verdict">
      {check.status === "error" ? (
        <div className="hx-flow-tone-alert" data-testid="flow-no-verdict">
          {t("flowui.check.noVerdict")}
        </div>
      ) : null}
      {check.when ? (
        <div>
          <WhenNote when={check.when} />
        </div>
      ) : null}
      {head.length ? (
        <div data-testid="flow-findings" data-count={findings.length}>
          <div className="hx-flow-label">{t("flowui.check.findings", { n: findings.length })}</div>
          {table(head)}
          {rest.length ? (
            <details className="hx-flow-details" data-testid="flow-findings-more">
              <summary>{t("flowui.check.more", { n: rest.length })}</summary>
              {table(rest)}
            </details>
          ) : null}
        </div>
      ) : null}
      {check.evidence?.length ? (
        <div data-testid="flow-evidence">
          <div className="hx-flow-label">{t("flowui.check.evidence")}</div>
          <ul className="hx-flow-list">
            {check.evidence.map((e) => (
              <li key={e.path}>
                <code>{e.path}</code>{" "}
                <span className="hx-flow-faint" title={e.sha256}>
                  {[e.sha256.slice(0, 12), formatBytes(e.size)].filter(Boolean).join(" · ")}
                </span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {metrics.length ? (
        <div data-testid="flow-metrics">
          <div className="hx-flow-label">{t("flowui.check.metrics")}</div>
          <dl className="hx-flow-dl">
            {metrics.map(([k, v]) => (
              <div key={k} className="hx-flow-kv">
                <dt>{k}</dt>
                <dd>{v}</dd>
              </div>
            ))}
          </dl>
        </div>
      ) : null}
      {facts.length ? (
        <div data-testid="flow-facts">
          <div className="hx-flow-label">{t("flowui.check.facts")}</div>
          <dl className="hx-flow-dl">
            {facts.map(([k, v]) => (
              <div key={k} className="hx-flow-kv">
                <dt>{k}</dt>
                <dd>{v}</dd>
              </div>
            ))}
          </dl>
        </div>
      ) : null}
    </div>
  );
}

/** One check on a line — mark, label, detail, its findings counted — opening on its details when it has any. */
export function CheckLine({ check }: { check: CheckRec }) {
  const t = useT();
  const tone = checkTone(check.status);
  const line = (
    <>
      <span aria-hidden="true">{checkMark(check.status)}</span> <strong>{check.label || t("flowui.exit." + check.kind)}</strong>
      {check.status === "error" ? <span className="hx-flow-pill hx-flow-tone-alert">{t("flowui.task.check.error")}</span> : null}
      {check.detail !== undefined && check.detail !== null && check.detail !== "" ? <span className="hx-flow-faint"> {clipped(check.detail)}</span> : null}
      <FindingCounts check={check} />
      {check.when ? <WhenNote when={check.when} /> : null}
    </>
  );
  if (!hasVerdictDetails(check) && check.status !== "error") return <span className={`hx-flow-tone-${tone}`}>{line}</span>;
  return (
    <details className="hx-flow-details hx-flow-check" data-testid="flow-check-details">
      <summary className={`hx-flow-tone-${tone}`}>{line}</summary>
      <CheckDetails check={check} />
    </details>
  );
}

/** Checks on a line each. */
export function CheckList({ checks, testid }: { checks: CheckRec[]; testid?: string }) {
  return (
    <ul className="hx-flow-list hx-flow-checks" data-testid={testid}>
      {checks.map((c, i) => (
        <li key={i} data-status={c.status} data-kind={c.kind} data-cond={c.cond ?? undefined}>
          <CheckLine check={c} />
        </li>
      ))}
    </ul>
  );
}
