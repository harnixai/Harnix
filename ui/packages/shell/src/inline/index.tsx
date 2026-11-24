/**
 * The inline points extension packages declare (`[inline]` in a manifest), drawn by the shell
 * (harnix-ext-package.md §6.5): no code of the package's runs in the page for any of them. What the shell
 * registers for a package goes through the same points a native extension's registrations do, signed
 * with the package's id, so the diagnostics name it and a later registration still wins:
 *
 * - `tool.row` — its tools' calls, with the row its manifest describes (`ToolRow.tsx`);
 * - `flow.block` — the entries it appends to a session whose event is a declared kind, as cards
 *   (`Card.tsx`);
 * - `command` — its `/` commands and `@` sources, whose candidates its backend's
 *   `<id>.complete` answers; a `/` candidate may name one of its methods, which choosing it
 *   runs. The menus are the shell's, as they are for every command;
 * - `sidebar.group` — not a registration: one of its spaces' left column, grouped as declared
 *   (`Grouping.tsx`). The product's own lists keep their grouping;
 * - `session.action` — an entry in a session's menu or title bar that calls one of its methods with
 *   the session (`{instance, session_id, space}`), after the shell's own confirmation if it says so;
 * - `shortcut` — a key that calls one of its methods (`{space, session}`) or opens one of its own
 *   surfaces (a dialog, a sidebar tab). The key is checked at install and again by the registry, and
 *   the person can change it in Settings like any other.
 *
 * Followed from `packages.list`: a package that starts has its points drawn, one that stops or
 * is updated has them taken back (and registered afresh), without the page being reloaded.
 */

import type { Block, BlockOf } from "@harnix/core/state";
import { useSyncExternalStore } from "react";
import { t, type ActionPlace, type ActionTarget, type CommandCandidate, type CommandContext, type Contributions, type Point, type ShortcutContext } from "@harnix/react";

import type { App } from "../app.ts";
import { APPS_LIST, APPS_TOPIC } from "../constants.ts";
import { topicsOf } from "../topics.ts";
import { hostDialogs } from "../host-dialogs.tsx";
import { openSurface } from "../surfaces/register.tsx";
import { packagesOf, toolNames, type CommandDecl, type RuntimePackage, type SessionActionDecl, type ShortcutDecl } from "./packages.ts";
import { InlineCard, type Entry } from "./Card.tsx";
import { localized, words, type Text } from "./template.ts";
import { InlineToolRow, inlineTitle } from "./ToolRow.tsx";

export { GroupedSessions, groupingOf } from "./Grouping.tsx";
export { packagesOf, type Inline } from "./packages.ts";

/** Start following the packages, once this page can (`packages.list` is reachable). */
export function startInline(app: App): void {
  let started = false;
  const start = () => {
    if (started || !app.snapshot.reachable.includes(APPS_LIST)) return;
    started = true;
    off();
    const watch = packagesOf(app);
    const made = new Map<string, { key: string; ids: [Point, string][] }>();
    topicsOf(app.conn).subscribe(APPS_TOPIC, {}, (value) => {
      watch.take(value);
      const running = new Map(watch.running().map((a) => [a.id, a]));
      for (const [id, was] of made) {
        const now = running.get(id);
        if (now && declared(now) === was.key) continue;
        for (const [point, cid] of was.ids) app.registry.unregister(point, cid, id);
        made.delete(id);
      }
      for (const a of running.values()) {
        if (!made.has(a.id)) made.set(a.id, { key: declared(a), ids: registerInline(app, a) });
      }
    });
  };
  const off = app.subscribe(start);
  start();
}

/** What `a` declares, as one string: when it changes, its registrations are made again. */
function declared(a: RuntimePackage): string {
  return JSON.stringify([a.title, a.inline]);
}

/** Register what `a` declares; answers what was registered. */
export function registerInline(app: App, a: RuntimePackage): [Point, string][] {
  const r = app.registry;
  const made: [Point, string][] = [];
  const rows = new Map((a.inline.tool_row ?? []).flatMap((decl) => toolNames(a.id, decl.tool).map((name) => [name, decl] as const)));
  if (rows.size) {
    const id = "inline.tool_row";
    const contribution: Contributions["tool.row"] = {
      id,
      match: (block) => rows.has(block.name),
      render: (block) => <InlineToolRow app={app} owner={a} decl={rows.get(block.name)!} block={block} />,
      title: (block) => inlineTitle(rows.get(block.name)!, block),
    };
    if (r.register("tool.row", contribution, a.id)) made.push(["tool.row", id]);
  }
  const kinds = new Map((a.inline.flow_block ?? []).map((decl) => [decl.kind, decl]));
  if (kinds.size) {
    const id = "inline.flow_block";
    const ns = `${a.id}`;
    const entryOf = (block: Block): Entry | null => {
      if (block.kind !== "custom" || (block as BlockOf<"custom">).type !== "entry") return null;
      const entry = (block as BlockOf<"custom">).data as Entry | null;
      return entry && entry.ns === ns && typeof entry.event === "string" && kinds.has(entry.event) ? entry : null;
    };
    const contribution: Contributions["flow.block"] = {
      id,
      match: (block) => entryOf(block) !== null,
      render: (block) => {
        const entry = entryOf(block)!;
        return <InlineCard key={entry.id} app={app} owner={a} decl={kinds.get(entry.event!)!} entry={entry} />;
      },
    };
    if (r.register("flow.block", contribution, a.id)) made.push(["flow.block", id]);
  }
  for (const decl of a.inline.command ?? []) {
    const contribution = command(app, a, decl);
    if (r.register("command", contribution, a.id)) made.push(["command", contribution.id]);
  }
  for (const decl of a.inline.session_action ?? []) {
    const contribution = sessionAction(app, a, decl);
    if (r.register("session.action", contribution, a.id)) made.push(["session.action", contribution.id]);
  }
  for (const decl of a.inline.shortcut ?? []) {
    const contribution = shortcut(app, a, decl);
    if (r.register("shortcut", contribution, a.id)) made.push(["shortcut", contribution.id]);
  }
  return made;
}

/** One declared session action: shown for a session (not for a tool call or a message), it calls the package's method with that session. */
function sessionAction(app: App, a: RuntimePackage, decl: SessionActionDecl): Contributions["session.action"] {
  const label = () => localized(decl.title);
  return {
    id: `${a.id}.${decl.id}`,
    at: (decl.at?.length ? decl.at : ["menu"]) as ActionPlace[],
    ...(decl.icon ? { icon: decl.icon } : {}),
    label,
    match: (target: ActionTarget) => target.kind === "session",
    async run(target: ActionTarget) {
      if (target.kind !== "session") return;
      if (decl.confirm && !(await hostDialogs(app).confirm(localized(decl.confirm), { confirm: label() }))) return;
      await app.call(`${a.id}.${decl.method}`, { instance: target.session.instance, session_id: target.session.sessionId, space: target.space });
      app.notice(t("packages.command.done", { command: label() }));
    },
  };
}

/** One declared shortcut: a method of the package called with where the key was pressed, or one of its surfaces opened. */
function shortcut(app: App, a: RuntimePackage, decl: ShortcutDecl): Contributions["shortcut"] {
  return {
    id: `${a.id}.${decl.id}`,
    title: () => localized(decl.title),
    keys: decl.keys,
    ...(decl.scope ? { scope: decl.scope as ShortcutContext["scope"] } : {}),
    async run(ctx: ShortcutContext) {
      if (decl.surface) {
        if (!openSurface(app, a.id, decl.surface)) app.notice(t("packages.shortcut.noSurface", { name: a.title, surface: decl.surface }), "error");
        return;
      }
      if (!decl.method) return;
      await app.call(`${a.id}.${decl.method}`, { space: ctx.space, session: ctx.session ? { instance: ctx.session.instance, session_id: ctx.session.sessionId } : null });
    },
  };
}

interface Candidate {
  replacement?: unknown;
  label?: Text;
  description?: Text;
  call?: { method?: unknown; params?: unknown };
  done?: Text;
}

/** One declared command: asked of the backend, and only candidates of its own name taken. */
function command(app: App, a: RuntimePackage, decl: CommandDecl): Contributions["command"] {
  const prefix = `/${decl.name}`;
  return {
    id: `inline.command.${decl.trigger}${decl.name}`,
    // The manifest admits only the two; the declaration says `string`.
    trigger: decl.trigger as "/" | "@",
    async complete(query: string, ctx?: CommandContext): Promise<CommandCandidate[]> {
      const answer = await app.call<{ candidates?: Candidate[] } | null>(`${a.id}.complete`, {
        trigger: decl.trigger,
        name: decl.name,
        query,
        space: ctx?.space ?? null,
        session: ctx?.session ? { instance: ctx.session.instance, session_id: ctx.session.sessionId } : null,
      });
      const candidates = Array.isArray(answer?.candidates) ? answer!.candidates : [];
      const out: CommandCandidate[] = [];
      for (const c of candidates.slice(0, 50)) {
        if (typeof c?.replacement !== "string" || !c.replacement.trim()) continue;
        const replacement = c.replacement;
        // A `/` candidate is one of its own commands, or nothing: it does not take another's name.
        if (decl.trigger === "/" && !replacement.startsWith(prefix)) continue;
        const description = localized(c.description) || localized(decl.description);
        const candidate: CommandCandidate = {
          replacement,
          label: localized(c.label) || words(replacement).trim(),
          description,
          source: a.title,
        };
        const method = c.call?.method;
        if (decl.trigger === "/" && typeof method === "string" && method) {
          const params = c.call?.params && typeof c.call.params === "object" ? c.call.params : {};
          candidate.run = async () => {
            await app.call(`${a.id}.${method}`, params);
            app.notice(localized(c.done) || t("packages.command.done", { command: replacement.trim() }));
          };
        }
        out.push(candidate);
      }
      return out;
    },
  };
}

/** The left column's mark on a space an installed package brought: `owner` is the space's. */
export function AppMark({ app, owner }: { app: App; owner: string }) {
  const watch = packagesOf(app);
  useSyncExternalStore(watch.subscribe, watch.getVersion);
  const a = watch.get(owner);
  if (!a || !watch.marked()) return null;
  const title = t("packages.mark.title", { name: a.title, trust: t(`packages.trust.${a.trust}`) });
  return <span className="package-mark" data-testid="space-package-mark" data-trust={a.trust} title={title} aria-label={title} />;
}
