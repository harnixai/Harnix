/**
 * The conversation components' text as one typed table: what `<HarnixUiProvider strings>` takes,
 * whole or in part, and what `useStrings()` gives a component.
 *
 * The words themselves are in the dictionaries (`i18n/*.ts`, the `chat.*` keys), with the rest of
 * the interface's: one place to write them, one test keeping the two languages' keys and
 * placeholders the same, one term list (`tests/style-lint.mjs`). Both live in `@harnix/react`, so
 * the components need nothing of the shell to speak either language. A table is made for a
 * language at a time (`uiStrings`), and a sentence that takes values is a whole sentence per case
 * in the dictionaries, never pieces put together here.
 */

import { failureClass, failureFacts, serviceSaid, type FailureClass, type FailureFacts } from "@harnix/core/state";
import { errorText } from "@harnix/core";
import { FEEDBACK_CATEGORIES, type FeedbackCategory } from "@harnix/core/protocol";
import { t, translate, type Locale } from "./i18n/index";

const FAIL_KEYS: Record<FailureClass, string> = {
  no_model: "noModel",
  auth: "auth",
  billing: "billing",
  model_rejected: "modelRejected",
  rate_limited: "rateLimited",
  overloaded: "overloaded",
  model_unavailable: "modelUnavailable",
  providers_unavailable: "providersUnavailable",
  session_busy_turn: "sessionBusyTurn",
  session_busy_background: "sessionBusyBackground",
  context_too_long: "contextTooLong",
  egress_denied: "egressDenied",
  engine_down: "engineDown",
  instance_unavailable: "instanceUnavailable",
  extension_unavailable: "extensionUnavailable",
  deadline: "deadline",
};

/** The permission modes the dictionaries name (`chat.permission.<mode>`). */
const PERMISSION_LEVELS = ["default", "acceptEdits", "plan", "dontAsk", "bypassPermissions"];

export interface HarnixUiStrings {
  untitled: string;
  connOpen: string;
  connConnecting: string;
  connClosed: string;
  connIncompatible: string;
  loading: string;
  openFailed: (error: string) => string;
  replayTruncated: string;
  olderHidden: (count: number) => string;
  empty: string;
  inputPlaceholder: string;
  inputPlaceholderRunning: string;
  send: string;
  interrupt: string;
  interruptFailed: (error: string) => string;
  sendFailed: (error: string) => string;
  running: string;
  runningElsewhere: string;
  queued: (index: number) => string;
  queueRemove: string;
  queueEdit: string;
  queueSave: string;
  queueCancel: string;
  removeAttachment: string;
  uploading: string;
  interrupted: string;
  turnFailed: (error: string) => string;
  /** A failure the interface has words for (what happened, what to do next); none for one it does not know. */
  explainFailure: (cls: FailureClass, facts: FailureFacts) => string | undefined;
  openModels: string;
  stopReason: (reason: string, message?: string) => string;
  /** 人的话被拒收（ipdrun-13）：`reason` 是理由；`text` 是被拒的那句，只在它不在流里时给（steer）。 */
  messageRefused?: (reason: string, text?: string) => string;
  /** The engine gave a steered message back: the turn ended before it was read. */
  steerReturned: (text: string) => string;
  turnUnrecorded: string;
  tokens: (count: number) => string;
  cached: (count: number) => string;
  toolInput: string;
  toolResult: string;
  toolError: string;
  toolRunning: string;
  /** A call a permission prompt is open for. */
  toolAwaiting: string;
  toolFailed: string;
  result: string;
  image: string;
  injectedContext: string;
  /** 一次压缩的一行：知道前后几条时说压了几条，知道省了多少时也说。 */
  compacted: (facts: { before?: number; after?: number; saved?: number }) => string;
  thinking: string;
  subagent: string;
  subagentDone: string;
  permRequest: (tool: string) => string;
  permOrigin: (command: string) => string;
  /** `decision` is one of the `permDecision*` texts of the same table. */
  permAnswered: (decision: string, tool: string) => string;
  permAllowOnce: string;
  permAllowSession: string;
  permAllowLocal: string;
  permAllowLocalHint: string;
  permDeny: string;
  permDecisionAllow: string;
  permDecisionDeny: string;
  permDecisionTimeout: string;
  permDecisionWithdrawn: string;
  permDecisionElsewhere: string;
  permCountdown: (seconds: number) => string;
  /* The other asks: a model's question, a plan's review, an MCP server's form or page. */
  askQuestion: string;
  askOther: string;
  askOtherPlaceholder: string;
  askSubmit: string;
  askDecline: string;
  askReplied: (text: string) => string;
  askDeclined: string;
  askTimeout: string;
  askElsewhere: string;
  planHead: string;
  planEmpty: string;
  planAllowed: string;
  planApprove: string;
  planRequestChanges: string;
  planFeedbackPlaceholder: string;
  planSendFeedback: string;
  planApproved: string;
  planChangesRequested: (text: string) => string;
  planChangesRequestedBare: string;
  elicitHead: (server: string) => string;
  elicitFrom: (server: string) => string;
  elicitLimited: string;
  elicitAccept: string;
  elicitOpenUrl: string;
  elicitUrlHost: (host: string) => string;
  elicitUrlDone: string;
  elicitDecline: string;
  elicitCancel: string;
  elicitChoose: string;
  elicitAccepted: string;
  elicitDeclined: string;
  elicitCancelled: string;
  elicitRequired: string;
  elicitNumber: string;
  elicitInteger: string;
  elicitRange: string;
  elicitLength: string;
  elicitUnsupported: string;
  answerFailed: (error: string) => string;
  sessions: string;
  newSession: string;
  noSessions: string;
  dismiss: string;
  /* 会话组件（ChatPanel） */
  assistant: string;
  back: string;
  selected: string;
  clearSelection: string;
  replying: string;
  thinkingLive: string;
  thoughtFor: (seconds: number) => string;
  working: string;
  escToInterrupt: string;
  /** The first Escape of a running turn: the second interrupts it. */
  escAgainToInterrupt: string;
  copy: string;
  copied: string;
  queuedInFlow: string;
  /** 交给正在跑的一轮、还没进对话 */
  steerPending: string;
  /** 在这一轮的步骤边界进了对话 */
  steerDelivered: string;
  stop: string;
  stopHint: string;
  sendHint: string;
  readOnly: string;
  commands: string;
  noCommands: string;
  mentions: string;
  noMentions: string;
  toolInterrupted: string;
  toolDone: string;
  readLines: (n: number) => string;
  editLines: (added: number, removed: number) => string;
  wroteLines: (n: number) => string;
  results: (n: number) => string;
  expand: string;
  collapse: string;
  options: string;
  collapseDiffs: string;
  collapseDiffsHint: string;
  attach: string;
  voice: string;
  model: string;
  /** The model button's label for screen readers: "Model: <name>". */
  modelOf: (model: string) => string;
  /** The model button when no model is configured. */
  modelUnset: string;
  modelUnsetHint: string;
  needsBackend: string;
  contextUsage: (tokens: number, max: number | null) => string;
  retry: string;
  /* 对回答的反馈 */
  feedbackUp: string;
  feedbackDown: string;
  feedbackUpTitle: string;
  feedbackDownTitle: string;
  feedbackCategoryLabel: string;
  feedbackCategory: (category: FeedbackCategory) => string;
  feedbackNote: string;
  /** 对话框里的一行小字：反馈记在哪里、谁看得见。 */
  feedbackPrivacy: string;
  feedbackSubmit: string;
  feedbackUpdate: string;
  feedbackRetract: string;
  feedbackCancel: string;
  plusMenu: string;
  uploadFile: string;
  uploadImage: string;
  insertCommand: string;
  insertCommandHint: string;
  attachFootReady: string;
  modelCustom: string;
  modelFootSwitch: string;
  /** 模型菜单里推理强度那一排的名字 */
  effort: string;
  /** 模型菜单里思考开关那一排的名字 */
  thinkingMode: string;
  /** 「随设置」：会话没有自己的值；带上设置的值（知道时） */
  followSettings: (value: string | null) => string;
  /** 一档推理强度的名字（`low` … `max`） */
  effortLevel: (level: string) => string;
  /** 一种思考开关的名字（`auto`、`off`、`on`） */
  thinkingLevel: (mode: string) => string;
  /** 权限模式按钮与菜单的名字 */
  permissionMode: string;
  /** 按钮的无障碍名：会话此刻的权限模式 */
  permissionModeOf: (mode: string) => string;
  /** 一种权限模式的名字（`default`、`acceptEdits`、`plan`、`dontAsk`、`bypassPermissions`）；不认识的照原样 */
  permissionLevel: (mode: string) => string;
  /** 权限菜单的小字：对在跑的会话立即生效 */
  permissionFoot: string;
  /** 权限菜单的小字：新会话从选的模式开始 */
  permissionFootNew: string;
  /** 设置把会话夹在了比要的更窄的模式：它在 `mode`，要的是 `requested` */
  permissionClamped: (mode: string, requested: string) => string;
  screenshot: string;
  mentionItem: string;
  mentionItemHint: string;
  attachFoot: string;
  sessionOptions: string;
  stationOptions: string;
  deepThinking: string;
  deepThinkingHint: string;
  webSearch: string;
  autoCompact: string;
  modelFoot: string;
  context: string;
  /** 上下文弹层的小字：自动压缩从哪里开始（百分比） */
  autoCompactAt: (percent: number) => string;
  interruptStep: string;
}

/** The table in one language, read from the dictionaries. */
export function uiStrings(locale: Locale): HarnixUiStrings {
  const s = (key: string, vars?: Record<string, unknown>) => translate(locale, `chat.${key}`, vars);
  const allow = s("permDecisionAllow");
  const deny = s("permDecisionDeny");
  const withdrawn = s("permDecisionWithdrawn");
  const elsewhere = s("permDecisionElsewhere");
  return {
    untitled: s("untitled"),
    connOpen: s("connOpen"),
    connConnecting: s("connConnecting"),
    connClosed: s("connClosed"),
    connIncompatible: s("connIncompatible"),
    loading: s("loading"),
    replayTruncated: s("replayTruncated"),
    empty: s("empty"),
    inputPlaceholder: s("inputPlaceholder"),
    inputPlaceholderRunning: s("inputPlaceholderRunning"),
    send: s("send"),
    interrupt: s("interrupt"),
    running: s("running"),
    runningElsewhere: s("runningElsewhere"),
    queueRemove: s("queueRemove"),
    queueEdit: s("queueEdit"),
    queueSave: s("queueSave"),
    queueCancel: s("queueCancel"),
    removeAttachment: s("removeAttachment"),
    uploading: s("uploading"),
    interrupted: s("interrupted"),
    toolInput: s("toolInput"),
    toolResult: s("toolResult"),
    toolError: s("toolError"),
    toolRunning: s("toolRunning"),
    toolAwaiting: s("toolAwaiting"),
    toolFailed: s("toolFailed"),
    result: s("result"),
    image: s("image"),
    injectedContext: s("injectedContext"),
    thinking: s("thinking"),
    subagent: s("subagent"),
    subagentDone: s("subagentDone"),
    permAllowOnce: s("permAllowOnce"),
    permAllowSession: s("permAllowSession"),
    permAllowLocal: s("permAllowLocal"),
    permAllowLocalHint: s("permAllowLocalHint"),
    permDeny: s("permDeny"),
    permDecisionAllow: s("permDecisionAllow"),
    permDecisionDeny: s("permDecisionDeny"),
    permDecisionTimeout: s("permDecisionTimeout"),
    permDecisionWithdrawn: s("permDecisionWithdrawn"),
    permDecisionElsewhere: s("permDecisionElsewhere"),
    steerReturned: (text) => s("steerReturned", { text }),
    turnUnrecorded: s("turnUnrecorded"),
    sessions: s("sessions"),
    newSession: s("newSession"),
    noSessions: s("noSessions"),
    dismiss: s("dismiss"),
    assistant: s("assistant"),
    back: s("back"),
    selected: s("selected"),
    clearSelection: s("clearSelection"),
    replying: s("replying"),
    thinkingLive: s("thinkingLive"),
    working: s("working"),
    escToInterrupt: s("escToInterrupt"),
    escAgainToInterrupt: s("escAgainToInterrupt"),
    copy: s("copy"),
    copied: s("copied"),
    queuedInFlow: s("queuedInFlow"),
    steerPending: s("steerPending"),
    steerDelivered: s("steerDelivered"),
    stop: s("stop"),
    stopHint: s("stopHint"),
    sendHint: s("sendHint"),
    readOnly: s("readOnly"),
    commands: s("commands"),
    noCommands: s("noCommands"),
    mentions: s("mentions"),
    noMentions: s("noMentions"),
    toolInterrupted: s("toolInterrupted"),
    toolDone: s("toolDone"),
    expand: s("expand"),
    collapse: s("collapse"),
    options: s("options"),
    collapseDiffs: s("collapseDiffs"),
    collapseDiffsHint: s("collapseDiffsHint"),
    attach: s("attach"),
    voice: s("voice"),
    model: s("model"),
    modelUnset: s("modelUnset"),
    modelUnsetHint: s("modelUnsetHint"),
    needsBackend: s("needsBackend"),
    retry: s("retry"),
    feedbackUp: s("feedbackUp"),
    feedbackDown: s("feedbackDown"),
    feedbackUpTitle: s("feedbackUpTitle"),
    feedbackDownTitle: s("feedbackDownTitle"),
    feedbackCategoryLabel: s("feedbackCategoryLabel"),
    // One the dictionaries do not name (a newer hub's) reads as "other".
    feedbackCategory: (category) => s(`feedbackCategory.${FEEDBACK_CATEGORIES.includes(category) ? category : "other"}`),
    feedbackNote: s("feedbackNote"),
    feedbackPrivacy: s("feedbackPrivacy"),
    feedbackSubmit: s("feedbackSubmit"),
    feedbackUpdate: s("feedbackUpdate"),
    feedbackRetract: s("feedbackRetract"),
    feedbackCancel: s("feedbackCancel"),
    plusMenu: s("plusMenu"),
    uploadFile: s("uploadFile"),
    uploadImage: s("uploadImage"),
    insertCommand: s("insertCommand"),
    insertCommandHint: s("insertCommandHint"),
    attachFootReady: s("attachFootReady"),
    modelCustom: s("modelCustom"),
    modelFootSwitch: s("modelFootSwitch"),
    effort: s("effort"),
    thinkingMode: s("thinkingMode"),
    followSettings: (value) => (value ? s("followSettingsValue", { value }) : s("followSettings")),
    effortLevel: (level) => (["low", "medium", "high", "xhigh", "max"].includes(level) ? s(`effort.${level}`) : level),
    thinkingLevel: (mode) => (["auto", "off", "on"].includes(mode) ? s(`thinking.${mode}`) : mode),
    permissionMode: s("permissionMode"),
    permissionModeOf: (mode) => s("permissionModeOf", { mode: PERMISSION_LEVELS.includes(mode) ? s(`permission.${mode}`) : mode }),
    permissionLevel: (mode) => (PERMISSION_LEVELS.includes(mode) ? s(`permission.${mode}`) : mode),
    permissionFoot: s("permissionFoot"),
    permissionFootNew: s("permissionFootNew"),
    permissionClamped: (mode, requested) =>
      s("permissionClamped", {
        mode: PERMISSION_LEVELS.includes(mode) ? s(`permission.${mode}`) : mode,
        requested: PERMISSION_LEVELS.includes(requested) ? s(`permission.${requested}`) : requested,
      }),
    screenshot: s("screenshot"),
    mentionItem: s("mentionItem"),
    mentionItemHint: s("mentionItemHint"),
    attachFoot: s("attachFoot"),
    sessionOptions: s("sessionOptions"),
    stationOptions: s("stationOptions"),
    deepThinking: s("deepThinking"),
    deepThinkingHint: s("deepThinkingHint"),
    webSearch: s("webSearch"),
    autoCompact: s("autoCompact"),
    modelFoot: s("modelFoot"),
    context: s("context"),
    interruptStep: s("interruptStep"),
    openFailed: (error) => s("openFailed", { error }),
    olderHidden: (count) => s("olderHidden", { count }),
    interruptFailed: (error) => s("interruptFailed", { error }),
    sendFailed: (error) => s("sendFailed", { error }),
    queued: (index) => s("queued", { index }),
    turnFailed: (error) => s("turnFailed", { error }),
    explainFailure: (cls, facts) => (FAIL_KEYS[cls] ? failureWords(cls, facts, locale) : undefined),
    openModels: s("openModels"),
    stopReason: (reason, message) =>
      reason === "budget_exceeded" ? (message ? s("stopBudgetSaid", { message }) : s("stopBudget")) : s("stopReason", { reason }),
    messageRefused: (reason, text) =>
      text ? (reason ? s("refusedTextBecause", { text, reason }) : s("refusedText", { text })) : reason ? s("refusedBecause", { reason }) : s("refused"),
    tokens: (count) => s("tokens", { count: count.toLocaleString() }),
    cached: (count) => s("cached", { count: count.toLocaleString() }),
    compacted: ({ before, after, saved }) =>
      before != null && after != null ? s(saved ? "compactedSaved" : "compactedCounts", { before, after, saved }) : s("compacted"),
    permRequest: (tool) => s("permRequest", { tool }),
    permOrigin: (command) => s("permOrigin", { command }),
    permAnswered: (decision, tool) => 
      decision === allow
        ? s("permAnsweredAllow", { tool })
        : decision === deny
          ? s("permAnsweredDeny", { tool })
          : decision === withdrawn
            ? s("permAnsweredWithdrawn", { tool })
            : decision === elsewhere
              ? s("permAnsweredElsewhere", { tool })
              : s("permAnsweredTimeout", { tool }),
    permCountdown: (seconds) => s("permCountdown", { seconds }),
    askQuestion: s("askQuestion"),
    askOther: s("askOther"),
    askOtherPlaceholder: s("askOtherPlaceholder"),
    askSubmit: s("askSubmit"),
    askDecline: s("askDecline"),
    askReplied: (text) => s("askReplied", { text }),
    askDeclined: s("askDeclined"),
    askTimeout: s("askTimeout"),
    askElsewhere: s("askElsewhere"),
    planHead: s("planHead"),
    planEmpty: s("planEmpty"),
    planAllowed: s("planAllowed"),
    planApprove: s("planApprove"),
    planRequestChanges: s("planRequestChanges"),
    planFeedbackPlaceholder: s("planFeedbackPlaceholder"),
    planSendFeedback: s("planSendFeedback"),
    planApproved: s("planApproved"),
    planChangesRequested: (text) => s("planChangesRequested", { text }),
    planChangesRequestedBare: s("planChangesRequestedBare"),
    elicitHead: (server) => s("elicitHead", { server }),
    elicitFrom: (server) => s("elicitFrom", { server }),
    elicitLimited: s("elicitLimited"),
    elicitAccept: s("elicitAccept"),
    elicitOpenUrl: s("elicitOpenUrl"),
    elicitUrlHost: (host) => s("elicitUrlHost", { host }),
    elicitUrlDone: s("elicitUrlDone"),
    elicitDecline: s("elicitDecline"),
    elicitCancel: s("elicitCancel"),
    elicitChoose: s("elicitChoose"),
    elicitAccepted: s("elicitAccepted"),
    elicitDeclined: s("elicitDeclined"),
    elicitCancelled: s("elicitCancelled"),
    elicitRequired: s("elicitRequired"),
    elicitNumber: s("elicitNumber"),
    elicitInteger: s("elicitInteger"),
    elicitRange: s("elicitRange"),
    elicitLength: s("elicitLength"),
    elicitUnsupported: s("elicitUnsupported"),
    answerFailed: (error) => s("answerFailed", { error }),
    thoughtFor: (seconds) => s("thoughtFor", { seconds }),
    readLines: (n) => s("readLines", { n }),
    editLines: (added, removed) => s("editLines", { added, removed }),
    wroteLines: (n) => s("wroteLines", { n }),
    results: (n) => s("results", { n }),
    contextUsage: (tokens, max) =>
      max
        ? s("contextUsageOf", { tokens: tokens.toLocaleString(), max: max.toLocaleString(), percent: Math.round((tokens / max) * 100) })
        : s("contextUsage", { tokens: tokens.toLocaleString() }),
    autoCompactAt: (percent) => s("autoCompactAt", { percent }),
    modelOf: (model) => s("modelOf", { model }),
  };
}

export const zhCN: HarnixUiStrings = uiStrings("zh-CN");
export const en: HarnixUiStrings = uiStrings("en");

/**
 * The words for a failure class, in the interface's language, or `locale`'s: a rate limit says how
 * long the service asked to wait when it said, and what it said about the limit, summed up.
 */
export function failureWords(cls: FailureClass, facts: FailureFacts, locale?: Locale): string {
  const say = (key: string, vars?: Record<string, unknown>) => (locale ? translate(locale, `chat.${key}`, vars) : t(`chat.${key}`, vars));
  if (cls !== "rate_limited") return say(`fail.${FAIL_KEYS[cls]}`);
  const said = serviceSaid(facts);
  const seconds = facts.retryAfterMs ? Math.ceil(facts.retryAfterMs / 1000) : undefined;
  if (seconds !== undefined) return said ? say("fail.rateLimitedWaitSaid", { seconds, said }) : say("fail.rateLimitedWait", { seconds });
  return said ? say("fail.rateLimitedSaid", { said }) : say("fail.rateLimited");
}

/**
 * A rejected call for a notice or banner: what happened and what to do next when the error is one
 * the interface knows (the code stays, in parentheses, for whoever supports it); the backend's own
 * words when it is not.
 */
export function explainError(e: unknown): string {
  const facts = failureFacts(e);
  const cls = failureClass(facts);
  if (!cls) return errorText(e);
  const tag = [facts.code !== undefined ? String(facts.code) : "", facts.kind ?? ""].filter(Boolean).join(" ");
  return tag ? `${failureWords(cls, facts)} (${tag})` : failureWords(cls, facts);
}
