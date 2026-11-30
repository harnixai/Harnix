/**
 * @harnix/react —— 会话的 React 组件（概念与架构 §5.2）。对话主干来自 IPDrun 的 nest-ui（Apache-2.0）：
 * 对话、工具行、权限卡、markdown、diff、队列、草稿；语音、上下文环、快捷回复这类产品面留在 IPDrun。
 * 样式在 `@harnix/react/styles.css`，只用 CSS 变量（令牌），明暗两套。
 *
 * 会话组件只有一个：ChatPanel（对话 / 转录两种样子，其余靠配置）。SessionView 是它的一种配置。
 */

export { HarnixUiProvider, useConnection, useHello, useHarnixClient, useSession, useStrings, useTurnOutline, type HarnixUiProviderProps } from "./context";
export { TurnRail, TICK_SPACING, type TurnRailProps } from "./chat/TurnRail";
export { TURN_NEXT, TURN_PREVIOUS, addTurnRail, currentTurnRail, registerTurnShortcuts, type TurnRailHandle } from "./chat/turnNav";
export { ChatPanel, type ChatPanelProps } from "./chat/ChatPanel";
export { ChatComposer, ContextRing, EFFORTS, PERMISSION_MODES, THINKING_MODES, ringValue, type Attached, type ChatComposerProps, type ComposerApi, type ModelOption, type ReasoningChange, type RingValue } from "./chat/ChatComposer";
export { TranscriptList, type TranscriptListProps } from "./chat/TranscriptList";
export { readDraft, writeDraft } from "./chat/drafts";
export { Avatar, ComposerNote, DiffView, QueuedBubble, SegmentRow, TranscriptToolRow, UnifiedDiffView } from "./chat/messages";
export type { ContextRingConfig } from "./chat/ChatComposer";
export {
  type ChatCommand,
  type ChatFeatures,
  type ChatHeaderConfig,
  type ChatIds,
  type ChatRenderers,
  type ChatRole,
  type ChatTone,
  type ChatTrust,
  type ChatVariant,
  type MentionItem,
  type QuickReply,
} from "./chat/types";
export {
  TOOL_NAMES,
  chipifyHtml,
  clockTime,
  compactTokens,
  duration,
  editOf,
  numberedDiff,
  splitIds,
  toolArgs,
  toolDisplayName,
  toolSummary,
  unifiedDiffRows,
  type DiffRow,
  type NumberedDiffLine,
} from "./chat/format";
export { SessionView, type SessionViewProps } from "./components/SessionView";
export { SUBAGENT_TAB } from "./components/SubagentTab";
export { TodoDock, TodoList } from "./chat/todo";
export { isTodoTool, latestTodos, todoNow, todoProgress, todosOf, type TodoItem, type TodoState } from "./chat/todos";
export { SessionList, type SessionListProps } from "./components/SessionList";
export { ConnectionBadge } from "./components/ConnectionBadge";
export { Bars, FigureTable, type Bar, type FigureColumn, type FigureTableProps } from "./components/Figures";
export { ContextReport, FactList, originLabel, type ContextReportData } from "./components/ContextReport";
export { BuiltinToolRow, Disclosure, STATUS_GLYPH, ToolDetails, argumentSummary, askedTool, clip, rowTitle, toolAsks, useToolState, type ToolAsks, type ToolRowContribution, type UserRowContribution } from "./components/blocks";
export { lineDiff, hunks, type DiffLine } from "./diff";
export { markdown, escapeHtml, type MarkdownOptions } from "./markdown";
export { zhCN, en, uiStrings, explainError, type HarnixUiStrings } from "./strings";
export { Icon } from "./chat/icons";
export { DISPLAY_DEFAULTS, FONT_SIZE_RANGE, accepts as displayAccepts, applyTypography, display, setDisplay, subscribeDisplay, useDisplay, type BusyEnter, type Display, type LinkOpening, type UsageDetail } from "./display";
export { GLYPHS, Glyph, glyphHtml, iconsFrom, toolGlyph } from "./glyph";
export { rowKeys, useRoving, type Roving } from "./roving";
export { ago, clock, compact, fileSize, megabytes, millis, since } from "./format";
export { DialogBody, DialogFoot, SettingsReload, SettingsRow, SettingsSection, SettingsValue, useSettingsReload, useSettingsVersion } from "./settings";
export {
  FieldForm,
  FieldsSection,
  checkField,
  isRisky,
  localFieldStore,
  toolPattern,
  type FieldDecl,
  type FieldDoc,
  type FieldFormProps,
  type FieldRisk,
  type FieldState,
  type FieldStore,
  type FieldType,
  type LocalField,
  type ModelLister,
} from "./fields";
export {
  focusables,
  isTop,
  layersVersion,
  listenForLayers,
  modalUp,
  popLayer,
  pushLayer,
  subscribeLayers,
  topLayer,
  useLayer,
  type Layer,
  type LayerSpec,
  type UseLayer,
} from "./layers";
export * from "./primitives/index";
export { MenuBox, type MenuBoxProps } from "./menu";
export { ModelSetupNote, SetupStep, dismissSetupStep, resetSetupSteps, setupStepDismissed, setupStepState, useSetupStep, type SetupStepState } from "./setup";
export {
  POINTS,
  SETTINGS_HOSTS,
  Registry,
  RegistryProvider,
  Contributed,
  useContributions,
  useRegistry,
  type ActionPlace,
  type ActionTarget,
  type Badge,
  type Declared,
  type Dispose,
  type PointSpec,
  type RegisterOptions,
  type SessionAction,
  type SettingsHost,
  type SettingsNeed,
  type CommandCandidate,
  type CommandContext,
  type Contributions,
  type ConversationView,
  type ConversationFollower,
  type FollowHandle,
  type DetailItem,
  type Point,
  type Refusal,
  type SidebarGroup,
  type SpaceContribution,
  type SpaceSecondary,
  type SpaceTab,
  tabsOf,
} from "./contrib";
export {
  RESOURCE_SCHEME,
  SIDEBAR_PRIORITIES,
  SIDEBAR_SCOPES,
  TabInfoProvider,
  candidates as sidebarCandidates,
  claim as sidebarClaim,
  effectiveTypes as sidebarTypes,
  guideEntries as sidebarGuideEntries,
  parseResource,
  patternMatches,
  priorityOf as sidebarPriorityOf,
  resourceAddress,
  typeOfKind as sidebarTypeOfKind,
  useTabInfo,
  type SidebarGuideEntry,
  type SidebarOpenOptions,
  type SidebarPriority,
  type SidebarResourceOptions,
  type SidebarScope,
  type SidebarTabType,
  type TabActions,
  type TabInfo,
} from "./sidebar";
export {
  SHORTCUT_SCOPES,
  chordId,
  chordOf,
  defaultKeys,
  keyLabel,
  keysProblem,
  parseKeys,
  pickShortcut,
  scopesOverlap,
  shortcutConflicts,
  shortcutPlatform,
  writeKeys,
  type Chord,
  type ShortcutBinding,
  type ShortcutCommand,
  type ShortcutContext,
  type ShortcutKeys,
  type ShortcutPlatform,
  type ShortcutScope,
} from "./shortcuts";
export { t, translate, useT, useLocale, setLocale, onLocaleChoice, currentLocale, localeChoice, addStrings, localizedDescription, DICTIONARIES, type Locale, type LocaleChoice, type Translate } from "./i18n/index";
export { developerMode } from "./developer";
export type { FlowBlockContribution } from "./chat/types";
export {
  CONVERSATION_VIEW,
  HostProvider,
  useCurrentSession,
  useHost,
  type HostApi,
  type HostEvent,
  type MenuItem,
  type SessionEventView,
  type SessionRef as HostSessionRef,
  type ShellContext,
  type TurnSettled,
} from "./host";
