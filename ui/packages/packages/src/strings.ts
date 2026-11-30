/**
 * The package's own words, as a language pack under the owner `packages` (`@harnix/react`'s own
 * dictionaries hold the rest of the section's text). Both dictionaries have the same keys and
 * placeholders; a test keeps them so.
 */

import type { Registry } from "@harnix/react";

export const STRINGS_OWNER = "packages";

/** Add the pack: `register` does it, and an application that draws the components without `register` calls this. */
export function registerPackagesStrings(registry: Registry): void {
  registry.strings("en", STRINGS.en, STRINGS_OWNER);
  registry.strings("zh-CN", STRINGS["zh-CN"], STRINGS_OWNER);
}

const en: Record<string, string> = {
  // The store's tab, when there is no store to reach yet.
  "packages.store.coming": "The store is coming soon",
  "packages.store.comingHint": "Nothing is wrong on this side: the extension store is not open yet. Install an extension from a file instead (Extensions → Install…).",
  // A publisher the installer offers to trust: a valid signature, nobody trusting its key yet.
  "packages.trust.offer": "Trust this publisher ({publisher})",
  "packages.trust.offerWhy":
    "Its signature is valid, but nobody here trusts that publisher yet. Trusting it lets the extension run, with the components this publisher compiled, as a store's extensions do (its interface in isolated frames, nothing more). You can take that back in Settings → Extensions.",
  "packages.trust.offered": "Signed by its publisher, whom nobody here trusts yet",
  "packages.trust.needed": "Tick the box to install it: it is installed only on that trust.",
  "packages.trust.key": "Key {key}",
  // The publishers the person trusted, and taking it back.
  "packages.trusted.title": "Publishers you trust",
  "packages.trusted.none": "None. A publisher you trust from an install dialog is listed here.",
  "packages.trusted.since": "since {date}",
  "packages.trusted.packages": "Installed on that trust: {names}",
  "packages.trusted.revoke": "Stop trusting",
  "packages.trusted.revokeConfirm": "Stop trusting {publisher}? What was installed on that trust is switched off: {names}.",
  "packages.trusted.revokeConfirmNone": "Stop trusting {publisher}? Nothing is installed on that trust.",
  "packages.trusted.revoked": "Stopped trusting {publisher}.",
  // Lines of a disclosure that came with `harnix:ext@3.2.0`.
  "packages.cap.prompt": "See what is said in the sessions of its own spaces, before the model does, and refuse it",
  "packages.cap.why.prompt": "Every message you send in its spaces reaches it first; it can stop a message, not change it.",
  "packages.cap.route": "Answer web requests sent to this app",
  "packages.cap.why.route": "Anyone who can reach this app at that address can send it a request, with no credential of yours.",
};

const zh: Record<string, string> = {
  "packages.store.coming": "商店即将上线",
  "packages.store.comingHint": "这边没有出错：扩展商店还没有开放。可以先从文件安装扩展（扩展 → 安装…）。",
  "packages.trust.offer": "信任这个发布者（{publisher}）",
  "packages.trust.offerWhy":
    "它的签名是真的，但这里还没有人信任这位发布者。信任之后，这个扩展会带着这位发布者编译的组件运行，和商店里的扩展一样（界面在隔离的 iframe 里，不多给别的）。可以随时在 设置 → 扩展 里收回。",
  "packages.trust.offered": "由它的发布者签名，而这里还没有人信任这位发布者",
  "packages.trust.needed": "勾上才能安装：只有在这份信任之上才装。",
  "packages.trust.key": "公钥 {key}",
  "packages.trusted.title": "你信任的发布者",
  "packages.trusted.none": "还没有。在安装框里信任的发布者会列在这里。",
  "packages.trusted.since": "自 {date}",
  "packages.trusted.packages": "靠这份信任装上的：{names}",
  "packages.trusted.revoke": "不再信任",
  "packages.trusted.revokeConfirm": "不再信任 {publisher}？靠这份信任装上的会被停用：{names}。",
  "packages.trusted.revokeConfirmNone": "不再信任 {publisher}？没有扩展是靠这份信任装上的。",
  "packages.trusted.revoked": "已不再信任 {publisher}。",
  "packages.cap.prompt": "在模型之前看到自己 space 的会话里说的话，并可以拒绝",
  "packages.cap.why.prompt": "你在它的 space 里发的每条消息都先给它；它能拦下一条，不能改它。",
  "packages.cap.route": "应答发给这个应用的网络请求",
  "packages.cap.why.route": "能连到这个应用的这个地址的人都可以给它发请求，不需要你的任何凭据。",
};

export const STRINGS = { en, "zh-CN": zh } as const;
