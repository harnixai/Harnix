// lines：solid、major 的第一站，进站就判，不调模型（lib/lines.js，自检用同一份）。
// 检视线与开发线同一个模型只告警、不挡：运行照跑，告警记在这一站，宿主在运行里显示。
// verify 菜单没有能用的 blackbox 一项就不过：两路合起来时用它跑黑盒测试，没有它双路开发没有可判的，
// 早在第一站说出来，免得两路都做完了才在合起来那一站卡住。设置钉在运行里：加了要重新起一次运行。
import { governanceFile, verifyMenu } from "../lib/governance.js";
import { REVIEWED, modelOf, reviewLineWarning, stagesOn } from "../lib/lines.js";
import { BLACKBOX, blackboxProblem } from "../lib/verify.js";

export default function (input, flow) {
  const FILE = governanceFile(flow);
  const path = String(input.flow || "").split("/").pop();
  const s = flow.settings || {};
  if (!REVIEWED.includes(path)) return { verdict: "pass", summary: `${path} 没有检视线`, findings: [] };
  const bb = blackboxProblem(verifyMenu(flow));
  if (bb) {
    const message = bb === "missing"
      ? `${path} 两路开发，合起来时要跑黑盒测试：${FILE} 的 verify 菜单要声明一项 ${BLACKBOX}（黑盒测试放哪、怎么跑，如 ${BLACKBOX}: {argv: [python3, -m, unittest, discover, -s, tests_blackbox, -q]}）。加上后重新起一次运行，或者先走 quick`
      : `${FILE} 的 verify.${BLACKBOX} 带了参数：合起来时跑的是整套黑盒测试，没有谁来填参数。去掉参数后重新起一次运行`;
    return { verdict: "fail", summary: message, findings: [{ rule: "lines", path: FILE, message }] };
  }
  const on = stagesOn(s, path);
  const line = (l) => modelOf(s, l) || "实例的缺省模型";
  const said = `开发线 ${line("build")}，测试线 ${line("tests")}${on.length ? `，检视线 ${line("review")}（检视点 ${on.join("、")}）` : "，检视点都关着"}`;
  const warning = reviewLineWarning(s, path);
  if (!warning) return { verdict: "pass", summary: said, findings: [] };
  return {
    verdict: "pass",
    summary: `${said}；告警：${warning}`,
    findings: [{ rule: "lines", severity: "warn", path: FILE, message: `${warning}。要另一双眼睛就改 ${FILE} 的 lines.review.model，下次起的运行才算` }],
  };
}
