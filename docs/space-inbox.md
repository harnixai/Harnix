# 同包 SPACE 定位与后台待办

适用于 0.5.0 开发分支的隔离页面和 WASM 后端。宿主管理定位消息与提醒，应用负责复核业务对象、修订、权限和决定。

## 从一个 SPACE 打开另一个 SPACE

```ts
await ext.spaces.switch("acme.review.detail", {
  location: { project: "p1", object: "SR-7", revision: 3 }
});
```

目标主页面在连接后注册监听。冷启动时 SDK 保留最新一次未交付的定位。每次切换都会撤销上一次请求，异步读取结束后须检查 signal。

```ts
const off = ext.spaces.onNavigate(async ({ requestId, location, signal }) => {
  const result = await ext.call("acme.review.lookup", { location });
  if (!signal.aborted) render(result, requestId);
});
// 页面销毁时调用 off()
```

定位仅限同包有页面的主 SPACE，每窗口独立，JSON 对象最多 16 KiB。切换成功表示宿主接受了请求。用户选错对象、授权过期或修订不匹配时，目标页应明确报错并清除旧详情。普通的 `ext.spaces.switch(space)` 继续可用，不重放定位。定位不会写入 URL 或共享存储。

## 从后台更新待办

在 `[capabilities].calls` 中按需声明 `packages.inbox.upsert`、`packages.inbox.resolve`、`packages.inbox.withdraw` 和 `packages.inbox.list`。由后端通过 `host.call` 调用，Sidecar 通过所属 WASM 转交。不要向页面开放任意转发接口。

```json
{
  "id": "review-7-v3",
  "revision": 1,
  "title": "规格需要人工评审",
  "level": "warning",
  "space": "acme.review.detail",
  "location": {"project":"p1","object":"SR-7","revision":3},
  "project_root": "/absolute/path/to/p1"
}
```

- `upsert` 创建或更新。标识由应用在项目内分配。项目事项必须传入可信项目的规范路径，省略表示该用户配置下的应用级事项。可传 `run` 绑定本应用同项目的活动 Flow，可传 `expires_at` 指定过期时间（Unix 毫秒）。等级为 `info` 或 `warning`。
- `resolve` 和 `withdraw` 传同一 `id`、`project_root` 和更高的 `revision`。每次更新使用递增的正整数，和业务对象的修订相互独立。重复或过时请求返回 `applied: false`。已经结束的事项使用新 ID 开启下一次处理。
- `list` 传 `{}`，返回本应用可见的 `items`。外壳订阅 `packages.inbox.changed` 刷新快照，事件不含业务详情。点击时由宿主再校验并定位，不会批准任务或执行工具。
- 状态保存在当前 Harnix 用户配置的应用安装目录，配对设备共享该配置的待办。前端断线或宿主重启后从磁盘恢复。项目失信、运行结束和应用停用后不提供可操作入口。卸载或清除应用数据会删除记录。

## 容量与恢复

每个应用最多保留 100 条活动待办，累计最多 4096 个项目与 ID 组合，含已结束事项的去重记录。每分钟最多接受 60 次写入尝试（更新已有事项为结束状态除外）。标题最多 240 个 UTF-8 字节，ID 最多 128 字节。达到限制会拒绝写入，应用应保留业务状态并处理错误。清除应用数据会一并清除去重记录。

外壳点击时将快照中的 `owner`、`project_root`、`id`、`revision` 和 `token` 传给仅设备可调用的 `packages.inbox.open`。更新或重装后旧快照失效。Flow 结束、项目授权变动和过期可能没有应用事件，外壳在有待办时每 3 秒复查，点击时仍需重新校验。

运行 `pnpm live --matrix inbox` 可在两种载体和两种传输拓扑下分组验证后端与 Chromium 双窗口。Sidecar 主动事件经 WASM 写入待办的验证在 `pnpm live --matrix sidecar` 中。
