// 治理文件放在项目目录（宿主布局的那个，Harnix 是 .harnix；flow.project.dir）的 governance/ 下：bundle.yaml 的
// settings.file、门禁的参数、skill 里写的都是 ${project_dir}/governance/…，脚本与命令从这里取同一个路径。
// 宿主没给项目目录时退回项目根下的 governance/（那时 settings.file 本身就读不成，启动已被拒）。
export function governanceFile(flow, name = "xforge.yaml") {
  const dir = flow.project && flow.project.dir;
  return dir ? `${dir}/governance/${name}` : `governance/${name}`;
}

// 项目的治理开关（README.md §1）：治理文件 xforge.yaml 的 governance。
// 文件由 bundle.yaml 的 settings 声明，运行启动时合并缺省钉住，flow.settings 给的就是那一份：运行里改文件不改这次的规则。
// 不再自己读文件：读文件的宿主读不了带 settings 的 bundle.yaml，留个回退也走不到。缺省只写在 bundle.yaml 一处，
// 这里照旧按"规格不写 false 就开、接口写 true 才开"解释，文件里写得不全也是这个意思。
export function governance(flow) {
  const g = (flow.settings && flow.settings.governance) || {};
  return { spec: g.spec !== false, interface: g.interface === true };
}

// 人声明的验证命令（README.md §1 的 verify 菜单），没有就是 null。命令与门禁都从这里读。和治理开关一样
// 来自钉住的 flow.settings：运行跑到一半有人改了菜单，这次运行的判据不跟着变（改了只管之后启动的运行）。
export function verifyMenu(flow) {
  const s = flow.settings || {};
  return s.verify || null;
}

// 关着的那条基线，它的门禁回这个：不是没过，是这个项目不欠它。
export function notOwed(which) {
  return { verdict: "pass", summary: `不欠（governance.${which}=false）`, findings: [] };
}
