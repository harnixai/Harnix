/**
 * `harnix-ui-bridge@3`: what a package's isolated frame and the shell say to each other.
 *
 * The shell makes the frame (`sandbox="allow-scripts allow-forms"`, an opaque origin, no network)
 * and, when its page has loaded, hands it one end of a `MessageChannel` — the only window message
 * of the protocol (`Connect`), sent once, to that frame alone. Everything after goes over the
 * port: requests (answered by a response with the same `id`), responses, and events (answered by
 * nothing). The frame speaks first: `hello`, answered with what it is (`Welcome`).
 *
 * The frame never gets the page's token, its connection, its DOM, or another package's
 * names: it asks, and the shell does — what the package's manifest lets it ask for (its own
 * `<id>.*` and its `[interface] calls`), and nothing else. Both sides import these types, so
 * this file is the protocol's definition.
 */

export const PROTOCOL = "harnix-ui-bridge@3";

/** The shell to a frame it made, once, with the port in `ports[0]`. */
export interface Connect {
  protocol: typeof PROTOCOL;
  type: "connect";
}

export interface Request {
  kind: "request";
  id: number;
  method: string;
  params?: unknown;
}

export interface Response {
  kind: "response";
  id: number;
  result?: unknown;
  error?: ErrorData;
}

export interface Event {
  kind: "event";
  name: string;
  data?: unknown;
}

export type Message = Request | Response | Event;

/**
 * Why a request failed:
 * - `refused` — the shell will not do it for this package (a name its manifest does not list,
 *   a session of another space, a link it may not open);
 * - `failed` — the shell tried, and it failed (the backend's error is the message);
 * - `unknown` — no such request;
 * - `invalid` — its params are not what the request takes;
 * - `closed` — the bridge went away before the answer came;
 * - `timeout` — no answer in time (the SDK's own connect).
 */
export type ErrorCode = "refused" | "failed" | "unknown" | "invalid" | "closed" | "timeout";

export interface ErrorData {
  code: ErrorCode;
  message: string;
  data?: unknown;
}

/** The kernel's points a surface may be on (a package's manifest, `[[surface]] point`). */
export type KernelSurfacePoint =
  | "space"
  | "space.sidebar"
  | "space.tab"
  | "space.secondary"
  | "details.panel"
  | "settings.section"
  | "home.card"
  | "sidebar.tab"
  | "conversation.view"
  | "modal";

/** Where a surface is: one of the kernel's, or a point another extension defines
 *  (`<extension>.<name>`, such as `harnix-app.home.panels`) whose definer takes surfaces. */
export type SurfacePoint = KernelSurfacePoint | (string & {});

/** The kernel's points whose frame fills its place rather than being sized to its content. */
export const FILLING_POINTS: readonly KernelSurfacePoint[] = ["space", "space.sidebar", "space.tab", "space.secondary", "details.panel", "sidebar.tab", "conversation.view"];

/** What a frame is: told at `hello`. */
export interface SurfaceInfo {
  /** The package's id. */
  ext: string;
  point: SurfacePoint;
  /** The surface's id, unique among the package's of its point. */
  id: string;
  /** The interface space it belongs to, for a space's surfaces. */
  space: string | null;
  /** What it was opened with: a modal's or a secondary panel's params, a details panel's item, a
   *  sidebar tab's `SidebarTabParams`, a conversation view's `SessionRef`, and for a panel on
   *  another extension's page the data part of what that page gives its panels. */
  params: unknown;
  /** Whether the shell sizes the frame to its content: the SDK reports its height. */
  autoHeight: boolean;
  /** Whether the package may ask the shell to open web pages (`openLink`). */
  links: boolean;
}

/** What the shell's look and state are, as far as a frame needs to follow them. */
export interface Environment {
  /** The theme in effect (the shell's choice resolved against the system's). */
  theme: "light" | "dark";
  /** The shell's design tokens, as their values for this theme and brand: `--name` → value. */
  tokens: Record<string, string>;
  locale: "en" | "zh-CN";
  /** The window is narrow (the shell's 960px break). */
  narrow: boolean;
  /** The frame can be seen: its place in the shell is on screen, and the page is visible. */
  visible: boolean;
  /** A dialog of the shell is over this frame: it takes no keys and no pointer until it closes. */
  modal: boolean;
  /** The keys the shell's commands have wherever the focus is, as `pressChord` writes them
   *  (`Meta+KeyK`): a press of one in the frame goes to the shell. Absent from an older shell: the
   *  three of `shellKey`. */
  keys?: string[];
}

/** A session, as the shell names one. */
export interface SessionRef {
  instance: string;
  sessionId: string;
}

/** An item a details panel draws: its `kind` is one of the package's (`<id>.<name>`). */
export interface DetailItem {
  kind: string;
  [key: string]: unknown;
}

/** What a `sidebar.tab` surface is opened with: the address or params the opener gave, and the
 *  session whose right column it is in. */
export interface SidebarTabParams {
  /** The `harnix-resource://` address it was opened for; null for a tab opened by its kind. */
  address: string | null;
  params: Record<string, unknown>;
  session: SessionRef | null;
}

/** What `sidebar.openResource` and `sidebar.openTab` take besides the address or kind. */
export interface SidebarOpenOptions {
  /** Handed to the tab as `SidebarTabParams.params`: JSON. */
  params?: Record<string, unknown>;
  /** The same content already open is focused rather than opened twice; false opens beside it. */
  revealIfOpened?: boolean;
}

/** A key pressed in a frame that is the shell's to act on (see `shellKey`). */
export interface KeyPress {
  key: string;
  code: string;
  meta: boolean;
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
}

export interface Welcome {
  surface: SurfaceInfo;
  env: Environment;
  /** The package's space's open session, if it has a space. */
  current: SessionRef | null;
}

/** What a frame asks of the shell: `params`, and what the response's `result` is. */
export interface FrameRequests {
  hello: { params: { sdk: string }; result: Welcome };
  /** A method: the package's own `<id>.*`, or one its `[interface] calls` lists. */
  call: { params: { method: string; params?: unknown }; result: unknown };
  /** A topic, the same way (`topic:<name>` in the calls). Values arrive as `topic` events. */
  subscribe: { params: { topic: string; params?: unknown }; result: { sub: number } };
  unsubscribe: { params: { sub: number }; result: null };
  "session.current": { params: Record<string, never>; result: SessionRef | null };
  /** Open a session of the package's own space, bringing that space to the front. */
  "session.open": { params: SessionRef; result: null };
  /** A new session, in the package's own space; opened there. */
  "harnix.session.create": { params: { scene?: string; options?: Record<string, unknown> }; result: SessionRef };
  "spaces.switch": { params: { space: string; location?: Record<string, unknown> }; result: null };
  /** Open a resource in the right sidebar: the shell's tab type that claims `address`
   *  (`harnix-resource://<type>/…`) draws it. Answers the tab's id. */
  "sidebar.openResource": { params: { address: string; options?: SidebarOpenOptions & { kind?: string } }; result: { tab: string } };
  /** Open a tab of the right sidebar by its kind: the package's own `sidebar.tab` surface
   *  (`<id>.<surface id>`), or one of its own space's tabs (`space.tab`), which is selected. */
  "sidebar.openTab": { params: { kind: string; options?: SidebarOpenOptions }; result: { tab: string } };
  /** Open the package's space's second side panel, with `params` for its frame. */
  "secondary.open": { params: { params?: unknown; title?: string }; result: null };
  "secondary.close": { params: Record<string, never>; result: null };
  /** Open Settings, on one of the package's sections. */
  "settings.open": { params: { section?: string }; result: null };
  "composer.insert": { params: { text: string }; result: null };
  /** A badge on the package's space entry; null, 0 or "" clears it. */
  badge: { params: { value: string | number | null }; result: null };
  /** A line the shell shows, under the package's name. */
  notify: { params: { text: string; level?: "info" | "error" }; result: null };
  copy: { params: { text: string }; result: null };
  /** One of the package's modal surfaces; answers what it closed with (null if dismissed). */
  openModal: { params: { id: string; params?: unknown }; result: unknown };
  /** The shell's own dialog: true when the person confirmed. */
  confirm: { params: { text: string; title?: string; confirm?: string; danger?: boolean }; result: boolean };
  /** A web page, outside: the shell asks the person first (`[interface] links`). */
  openLink: { params: { url: string }; result: boolean };
  /** A file, uploaded by the shell for the next message's attachments. */
  upload: { params: { name: string; type: string; data: ArrayBuffer }; result: { path: string } };
}

export interface FrameEvents {
  /** An auto-height surface's content height, in CSS pixels. */
  resize: { height: number };
  key: KeyPress;
  /** A modal surface closes itself, with what it answers its opener. */
  close: { result?: unknown };
  /** An error the page did not catch: for the shell's diagnostics. */
  error: { message: string };
}

export interface ShellRequests {
  /** The heartbeat: a frame that stops answering is shown as failed. */
  ping: { params: Record<string, never>; result: "pong" };
}

export interface Navigation {
  requestId: number;
  location: Record<string, unknown>;
}

export interface ShellEvents {
  navigate: Navigation | null;
  env: Environment;
  topic: { sub: number; value: unknown };
  /** A subscription the shell ended (the topic went away). */
  "topic.end": { sub: number; reason: string };
  /** The package's space's open session changed. */
  session: { current: SessionRef | null };
  /** A modal, secondary panel or details panel was given new params. */
  params: { params: unknown };
}

/** A press as the shell names its keys (`Environment.keys`): the modifiers held, then the
 *  physical key — `Ctrl+Alt+Shift+Meta+KeyK`, in that order. */
export function pressChord(press: KeyPress): string {
  return [press.ctrl && "Ctrl", press.alt && "Alt", press.shift && "Shift", press.meta && "Meta", press.code].filter(Boolean).join("+");
}

/** The keys a frame hands to the shell by default: its three shortcuts as they were first bound,
 *  and Escape where it closes something. A shell that says its `keys` widens or replaces the three. */
export function shellKey(press: KeyPress): "escape" | "new" | "sidebar" | "composer" | null {
  const mod = press.meta || press.ctrl;
  if (press.key === "Escape" && !mod) return "escape";
  if (mod && !press.alt && press.key.toLowerCase() === "k") return "new";
  if (mod && !press.alt && press.key === "\\") return "sidebar";
  if (mod && !press.alt && press.key === "/") return "composer";
  return null;
}

/** Whether the shell sizes a point's frame to its content: a card, a dialog or section, and a
 *  panel on another extension's page (a block in a page has no height of its own). */
export function sizedToContent(point: SurfacePoint): boolean {
  return !(FILLING_POINTS as readonly string[]).includes(point);
}

/** Whether a point's frame is drawn inside one of the shell's dialogs (Escape is the dialog's). */
export function inDialog(point: SurfacePoint): boolean {
  return point === "modal" || point === "settings.section";
}

/** Whether a frame of extension `ext` may call `name` (or subscribe to it, with `topic`): the
 *  package's own `<id>.*`, or a name its `[interface] calls` lists (`topic:<name>` for a
 *  topic). What it may then do with it is the server's to narrow: every call and subscription a
 *  frame makes carries the package's id, and the router takes what the page may do, what the
 *  interface lists and the row's scope. */
export function admits(ext: string, calls: readonly string[], name: string, topic: boolean): boolean {
  if (name.startsWith(`${ext}.`)) return true;
  return calls.includes(topic ? `topic:${name}` : name);
}
