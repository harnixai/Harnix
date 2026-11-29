/**
 * A `flow-author` tool call that changes something, named by what it acts on.
 *
 * The calls run without asking, so the row the call is drawn in — the `tool.row` this package
 * registers — is where the person sees what it acted on, read from the call's input: the flow
 * named in `flow` (the tool refuses if that is no longer the conversation's current flow), the name
 * and title of a flow being created, the part (skill, rule, policy, gate, hook) being written, the run (and station) a run tool acts
 * on (xops-03 §5), the flow a run is switched to, the gate tried, a bundle's command and its arguments.
 */

import { BuiltinToolRow, useT, type ToolRowContribution } from "@harnix/react";

import { RUN_TOOL_TARGETS, toolTarget, type ToolTarget } from "./model";

/** A tool block, as a `tool.row` contribution is handed it. */
export type ToolBlock = Parameters<ToolRowContribution["render"]>[0];

/** The line that names the target; null for a call it has nothing to say about. */
export function ToolTargetLine({ target }: { target: ToolTarget }) {
  const t = useT();
  const what = target.tool;
  const name = target.flow ?? target.part ?? "?";
  const text = RUN_TOOL_TARGETS.includes(what)
    ? t("flowui.target." + what, { run: target.run ?? "?", station: target.station ?? "?" })
    : what === "gate_try"
      ? target.part
        ? t("flowui.target.gate_try", { name: target.part })
        : t("flowui.target.gate_tryText")
      : what === "command"
        ? t(target.run ? "flowui.target.commandIn" : "flowui.target.command", { name, run: target.run ?? "" })
        : what === "create"
          ? t("flowui.target.create", { flow: name, title: target.title ?? name })
          : what === "update" && target.title
            ? t("flowui.target.updateTitled", { flow: name, title: target.title })
            : what === "start" && target.subject
              ? t("flowui.target.startOn", { flow: name, subject: target.subject })
              : t("flowui.target." + what, { flow: name, name, kind: t("flowui.part.kind." + (target.kind ?? "skill")) });
  return (
    <div className="hx-flow-tool-target" data-testid="flow-tool-target" data-tool={what} data-flow={target.flow ?? ""} data-part={target.part ?? ""} data-kind={target.kind ?? ""} data-run={target.run ?? ""}>
      {text}
    </div>
  );
}

/** The tool row: the target, then the shell's ordinary row. */
export function FlowToolRow({ block }: { block: ToolBlock }) {
  const target = toolTarget(block.name, block.input);
  return (
    <>
      {target ? <ToolTargetLine target={target} /> : null}
      <BuiltinToolRow block={block} />
    </>
  );
}
