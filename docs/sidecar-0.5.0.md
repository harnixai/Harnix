# Harnix 0.5.0 接口约定 · WASM、Sidecar 与 Flow

供 [#101](https://github.com/harnixai/harnix/issues/101) 的应用方并行开发。目标版本为 **0.5.0**，尚未发布。后台回调需要提醒用户时，见[同包 SPACE 定位与后台待办](space-inbox.md)。首批支持 macOS。文中程序名、事件名和业务数据仅为示例，所有应用共用同一接口。

## 1. 可以先独立开发的部分

- 原生程序从 stdin 逐行读取 JSON-RPC 2.0，向 stdout 逐行写响应和主动通知。任意语言均可。工作目录就是用户批准的项目。可立即用第 4 节的输入测试。
- WASM 后端使用既有 [WIT](../crates/pkg-vm/wit/ext.wit) 的 `host.call` 和 `on-topic`。先用第 3 节的应答模拟宿主。两种 WASM 载体使用相同接口。
- 多个 SPACE 共用一个应用后端。由后端维护 `(grant, handle, subscription) → SPACE 和回调` 的表，向各自的页面发布业务消息。宿主只知道应用及其订阅。不同应用之间不共享原生进程。
- Flow 是可选能力。程序启动、项目操作、主动通知均不依赖 Flow 或模型。用第 5 节单独对接流程。

## 2. 打包、安装和授权

在已有的常驻 backend-ext 包中合并以下清单。每个 TOML 表只声明一次。把下面的占位符换成最终制品的 64 位小写 SHA-256。macOS 签名等会改变字节的步骤须先完成。

```toml
[capabilities]
calls = ["packages.sidecar", "flow.start", "flow.list", "flow.get", "flow.history", "flow.cancel"]

[backend]
resident = "always"

[[sidecar]]
id = "worker"
mode = "persistent"
project = "read-write"

[[sidecar.target]]
platform = "aarch64-apple-darwin"
path = "sidecars/worker/aarch64-apple-darwin/worker"
sha256 = "<worker-sha256>"

[[sidecar]]
id = "report"
mode = "oneshot"
project = "read"

[[sidecar.target]]
platform = "aarch64-apple-darwin"
path = "sidecars/report/aarch64-apple-darwin/report"
sha256 = "<report-sha256>"
```

只用原生程序时，`calls` 只需 `packages.sidecar`。沿用 `harnix_api = 3` 与 `harnix:ext/backend-ext@3.0.0`。程序 ID 使用 1–64 个小写字母、数字或连字符。每个平台一个 target，Intel Mac 另加 `x86_64-apple-darwin`。路径位于包根目录的 `sidecars/<id>/<platform>/` 下，交付独立可执行文件。无匹配平台时该程序不可用。不要附带未声明的文件或链接。

```sh
shasum -a 256 sidecars/worker/aarch64-apple-darwin/worker
harnix-pack pack . --wasm path/to/component.wasm -o app.hxp
harnix-pack sign app.hxp --key path/to/publisher.key -o signed.hxp
```

使用 0.5.0 工具打包。新包后缀 `.hxp` 表示 Harnix App，旧 `.hxext` 保留安装兼容。普通安装沿用 `packages.installFile` 的披露和摘要同意流程。产品预装由产品配置 `[ext.packages.preinstall]`，以带引号的绝对文件路径为键、整个签名包的 SHA-256 为值，仍须通过签名准入。原生运行权限另行授予。

**仅设备端**能调用 `packages.sidecarGrant`。使用内置设置页时，应用无需自行实现授权 UI。以下对象分别是三次调用的参数。

```jsonl
{"action":"list","id":"example.app"}
{"action":"authorize","id":"example.app","program":"worker","project":"/Users/me/project","sha256":"<worker-sha256>","unrestricted":false}
{"action":"revoke","id":"example.app","grant":"G"}
```

list 返回 `{grants,allowUnrestricted}`，authorize 返回 `{"grant":"G"}`，revoke 返回 `{"revoked":true}`。每个程序、项目独立批准。授权在本次宿主运行期间有效，撤销、停用、升级、卸载或退出会结束相关进程。重启后重新获取授权。项目按规范路径和目录身份核对，移动或替换后应重新授权。

默认使用项目沙箱，权限取清单的 `read` 或 `read-write`。项目外工作树、网络、用户工具链等不可假定可用。隔离失败没有自动回退。仅当产品配置 `[ext.packages] allow_unrestricted_sidecars = true` 且用户另行勾选时，才可按当前系统用户权限运行。这时项目只是工作目录，读写范围不受项目沙箱约束。不要依赖继承的密钥、PATH 或用户环境。

## 3. WASM 后端接口

所有动作使用 `host.call("packages.sidecar", params_json)`，实际参数和返回值是 UTF-8 JSON 字符串。下表显示解码后的对象。G、H、S、R 是宿主返回的不透明字符串，不能自己构造。应用身份由宿主确定。WASM 不能指定可执行路径、命令行、进程环境或授权项目路径。

| 动作 | 参数示例 | 成功返回示例 |
|---|---|---|
| 列举本包授权 | `{"action":"list"}` | `[{"grant":"G","program":"worker","project":"/Users/me/project","sha256":"…","unrestricted":false,"handle":null}]` |
| 常驻启动并提前订阅 | `{"action":"open","grant":"G","events":["progress"]}` | `{"handle":"H","connected":true,"subscriptions":{"S":"progress"},"pending":0,"seq":0,"dropped":0,"deliveryErrors":0}` |
| 追加订阅 | `{"action":"subscribe","grant":"G","handle":"H","event":"changed"}` | `{"subscription":"S2"}` |
| 异步提交 | `{"action":"request","grant":"G","handle":"H","method":"verify","params":{"job":"J"},"timeout_ms":60000}` | `{"request":"R"}` |
| 查任务 | `{"action":"status","grant":"G","handle":"H","request":"R"}` | `{"state":"running"}` 或终态 |
| 查连接 | `{"action":"status","grant":"G","handle":"H"}` | 同 open 的连接状态 |
| 取消 | `{"action":"cancel","grant":"G","handle":"H","request":"R"}` | `{"state":"cancelled"}` |
| 注销 | `{"action":"unsubscribe","grant":"G","handle":"H","subscription":"S2"}` | `{"removed":true}` |
| 常驻短调用 | `{"action":"invoke","grant":"G","handle":"H","method":"ping","params":{}}` | `{"state":"done","result":42}` |
| 关闭连接 | `{"action":"close","grant":"G","handle":"H"}` | `{"closed":true}` |
| 一次性短调用 | `{"action":"run","grant":"G2","method":"report","params":{}}` | `{"state":"done","result":42}` |

G2 是 report 的独立授权。每个授权同时只能开一个进程。后端串行处理 open，第二个 SPACE 可通过 list 复用现有 handle，分别注册订阅。最后一个使用者再 close。open 的 events 能覆盖启动时就发出的通知。subscribe 和 unsubscribe 只管理宿主分发，业务层的开始或停止监听由应用自行定义。注销前已入队的消息可能晚到，回调按当前句柄和订阅表过滤。

**错误分两层**。权限不足、未知授权、句柄过期、连接已关、繁忙、请求不存在等由 WIT 返回 Err 字符串，避免依赖英文错误文本。原生业务失败返回 `{"state":"failed","error":{"code":-32001,"message":"verification failed"}}`。其他终态为 done、cancelled、timeout、disconnected。任务终态保留最近 64 条，关闭或撤权后不可查。业务证据和幂等键由应用持久化。长任务选择 request，稍后通过定时器或新的调用查询，避免在 WASM 回调里阻塞等待。

## 4. 原生程序协议与主动回调

每行一个 UTF-8 JSON 对象，以 LF 结束，写完立即 flush。stdout 专用于协议。不要把日志写到 stdout，也不要依赖宿主保存 stderr。启动后直接收发，无需握手。下面是可独立测试的固定输入，真实请求 ID 由宿主生成。

```jsonl
{"jsonrpc":"2.0","id":"R","method":"verify","params":{"job":"J"}}
```

程序可在响应前发送通知，也可在完全没有请求时主动上报。响应须原样返回字符串 id，result 与 error 二选一。通知必须省略 id。

```jsonl
{"jsonrpc":"2.0","method":"progress","params":{"job":"J","percent":50}}
{"jsonrpc":"2.0","id":"R","result":{"ok":true,"evidence":"out/report.json"}}
{"jsonrpc":"2.0","method":"changed","params":{"path":"README.md"}}
```

宿主把已订阅的通知投递给所属 WASM 后端的 `on-topic("$sidecar", value_json)`。示例为第一条通知的解码结果。

```json
{"grant":"G","program":"worker","handle":"H","subscription":"S","seq":1,"event":"progress","params":{"job":"J","percent":50}}
```

无需向公共 topic 注册。通知不会调用任意宿主方法。每条订阅独立分发，seq 按连接递增。关注 seq 缺口与 status 中的 dropped、deliveryErrors。连接退出时可能收到 `event="$disconnect"`，无 subscription。以 status 为准，关闭旧 handle 后再 open、重新订阅、按业务数据补读。无离线重放。

宿主取消指令如下。程序应持续读取 stdin，在后台处理长任务，支持协作取消，并在 EOF 后退出。

```jsonl
{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":"R"}}
```

cancelled 表示宿主停止等待，不能证明已完成的写入被撤回。迟到的结果被忽略。超时会关闭该进程并影响同连接的其他未完成任务。默认 30 秒，范围 1–300000 毫秒。常驻连接无订阅、无任务且空闲 5 分钟后退出。最多 32 个在途请求和 64 个订阅，单帧含换行至多 256 KiB。大文件保存在项目内，只返回相对路径和摘要。方法和事件名最长 128 字节，保留以 `$` 开头的名称。

## 5. Flow 接口

下表适用于应用管理运行。反向调用见 [Flow 调用 WASM 检查和步骤](flow-wasm.md)，包含清单、流程、结果和取消协议。

产品须启用 Flow。每个方法单独加入 calls，通过同一 `host.call` 调用。以下请求针对已安装的流程定义。

| 方法 | 参数 | 结果或限制 |
|---|---|---|
| flow.start | `{"flow":"review","subject":"repo","inputs":{}}` | 读取 run。组合流程可能返回 run 为 null 的 triage，此时尚未启动 |
| flow.list | `{"flow":"review","limit":10}` | 仅本应用发起的运行 |
| flow.get | `{"run":"RUN"}` | 读取 record |
| flow.history | `{"run":"RUN"}` | 从早到晚的运行历史 |
| flow.cancel | `{"run":"RUN","reason":"user stopped"}` | 取消本应用的运行 |
| flow.schema | `{"of":"definition"}` 或 `{"of":"run"}` | JSON Schema |
| flow.validate | `{"yaml":"…"}` | 校验定义，无保存权限 |

只声明实际需要的行。应用只能手动启动，不能冒充调度器、指定 from_session、shown_in、output_dir 或代用户确认。不要在 calls 里声明 flow.confirm，安装时就会被拒绝。指定 project_root 时须为宿主信任的项目，Sidecar 授权与 Flow 项目信任分别核对。Flow 的 run ID 与原生 request ID 独立，应用保存对应关系并分别处理取消。

## 6. 合并前联调清单

1. 应用方用固定输入逐行验证成功、业务失败、无请求通知、并发乱序返回、取消、EOF 和异常退出。用模拟宿主验证两个 SPACE 共享连接，注销一个后另一个仍收到同名事件。
2. 宿主方验证签名、摘要、拒绝访问、目录替换、撤销、升级和卸载。纯 WASM 包和旧包安装回归单独执行。
3. 双方使用同一签名制品，交叉覆盖预装与用户安装、同进程与独立进程载体、双工与分离流。macOS 真机验证只读、读写、项目外拒绝、无授权不启动。另行测试显式本机模式。
4. 对照应用证据与宿主终态，核对跨应用隔离、用户审批、断线重连和通知丢失后的补读。通过后再合并实现。
