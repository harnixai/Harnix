# Flow 调用 WASM 检查和步骤

适用于 Harnix 0.5.0 开发分支。应用可以把同一个业务函数用于独立检查和 Flow。独立检查从应用自己的界面方法调用业务函数，Flow 则通过下列专用入口调用它。只有 Flow 等待中的调用可以产生站点结果。无需模型、Shell 或重新编译 Harnix。

## 声明入口

以 `acme.spec` 为例，在常驻 `backend-ext` 的 `harnix-ext.toml` 中加入这些方法，并把需要调用的宿主接口合并到已有的 `[capabilities].calls` 中。

```toml
[capabilities]
calls = ["flow.start", "flow.get", "flow.cancel", "packages.sidecar"]

[[method]]
name = "checks.spec"
subject = "flow_gate"
flow_sidecar = "worker"

[[method]]
name = "steps.generate"
subject = "flow_step"
```

每个入口只声明一个角色。设备和其他应用不能调用该入口。使用 Worker 时，必须在包里[声明同名 Sidecar](sidecar-0.5.0.md)，并由用户对运行项目授权。纯 WASM 检查可去掉 `flow_sidecar` 和 `packages.sidecar`。宿主只对明确绑定的程序执行授权联查。

## 保存定义并启动

由用户或项目提供 Gate 文件 `gates/spec.yaml`。

```yaml
name: spec
kind: wasm
function: wasm:acme.spec/checks.spec
```

流程文件 `spec-review.yaml` 先生成规格，再执行检查。检查通过且包含高风险改动时，仍须等待人工确认。无法判定风险时也要求确认。

```yaml
name: spec-review
inputs:
  revision: {schema: {type: integer}}
stations:
  - id: generate
    executor: {kind: program, step: "wasm:acme.spec/steps.generate"}
    output: {type: object, required: [revision], properties: {revision: {type: integer}}}
    exit: [{kind: output}]
  - id: verify
    exit:
      - {kind: gate, gate: spec}
      - {kind: confirm, when: {gate: spec, fact: high_risk}}
```

由 `acme.spec` 后端调用 `flow.start`，例如传入
`{"flow":"spec-review","subject":"SR-42","inputs":{"revision":7},"project_root":"/path/to/project"}`。
运行所属应用由宿主从调用者身份确定。设备、其他应用、定时任务发起的运行不能调用此入口。项目须已加入并受信任。程序步骤的输出按站点 schema 校验，单任务步骤也可用 `when: {step: generate, path: revision, equals: 7}` 读取。

## 处理调用

宿主调用清单中的方法。下面是简化的首次请求。宿主生成的标识和摘要应按原值保存和返回。

```json
{
  "phase": "start",
  "execution": "EXEC",
  "digest": "SHA256",
  "role": "flow_gate",
  "target": "wasm:acme.spec/checks.spec",
  "binding": {"version":"1.0.0","manifest":"HASH","epoch":0,"grant":"GRANT"},
  "context": {
    "run":"RUN","flow":"spec-review","definition":"HASH","station":"verify","round":1,
    "subject":"SR-42","inputs":{"revision":7},"project_root":"/path/to/project",
    "outputs":{"generate":{"revision":7},"verify":null},
    "task":null,"item":null,"attempt":null,"retry":null,"handin":null,"output":null
  }
}
```

1. 收到 `start` 时检查对象和修订。快速任务直接返回 `done`。长任务通过 `binding.grant` 打开 Worker，使用 `packages.sidecar` 的 `request`，将句柄、请求 ID 和原始摘要按 `execution` 保存，返回 `{"state":"pending","execution":"EXEC","digest":"SHA256"}`。
2. 宿主约每 200 ms 以 `phase: poll` 再次调用同一入口。用保存的请求 ID 查 `status`，切勿再次启动任务。每次调用均受组件自身超时限制，整个检查或步骤最多 300 秒。
3. 完成时复核业务库中对象的当前修订。宿主能核对 Flow 输入、任务、轮次、应用版本和声明的授权，无法观察应用私有数据库的变动。若修订变化，应返回错误并用新修订重新启动。严禁把新摘要贴到旧结果上。
4. 取消、超时或检查失效时，宿主尽力发送 `{"phase":"cancel","execution":"EXEC","digest":"SHA256","context":{"run":"RUN"}}`。应用按原记录执行 `cancel` 并释放资源。取消应幂等，应用还需自行清理超时任务，以应对卸载或进程退出。

Gate 返回示例中，`facts` 提供条件值。业务约束由检查代码判定，例如待澄清项未清零或有效切片为零就返回 `fail`。证据路径相对于工作区，摘要为文件的 SHA-256，大小按字节计。应用负责证据内容的真实性。

```json
{"state":"done","execution":"EXEC","digest":"SHA256","result":{
  "verdict":"pass","summary":"有效切片 2 个",
  "facts":{"slices":2,"high_risk":true},
  "evidence":[{"path":"reports/spec.json","size":2,"sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"}]
}}
```

Step 则返回 `{"state":"done","execution":"EXEC","digest":"SHA256","result":{"revision":7}}`。结果不可为 null。Gate 只接受明确的 `pass`、`fail` 或 `error`。业务失败按既有返工规则处理，执行失败、缺失结果、过期回复或失去授权不能放行。重试或返工会产生新执行 ID。通过 `flow.get` 读取站点检查的 `facts`、`evidence` 和 `metrics.harnix_wasm`，步骤输出见任务的 `output`。审批只由有权用户完成。

可运行示例见 [签名应用 LIVE 测试](../tests/live/api/packages-flow.spec.ts)和 [WASM 示例组件](../examples/packages/showcase/component/src/lib.rs)。测试里的故意重放、固定证据和等待分支仅用于验收。
