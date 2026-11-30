/**
 * The settings panel: a section list on the left, the chosen section on the right.
 *
 * The frame is the shell's, and so are five sections every product has: the appearance and the keys first;
 * this page's diagnostics and what the product is last. Between them, whatever is registered at
 * `settings.section`, in order — the engine's settings, the plugins, the devices are UI packages'
 * like any application's. One registered `within` a section of the shell's is a block of that
 * section instead, after its own content: the packages as they run, the extensions' log, in the
 * diagnostics. A section that throws loses its page, not the panel: the nav stays usable.
 */

import { Fragment, useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { errorText } from "@harnix/core";
import { Contributed, DISPLAY_DEFAULTS, FONT_SIZE_RANGE, FieldForm, Glyph, SettingsReload, SettingsRow, SettingsSection, SettingsValue, display, localFieldStore, localeChoice, setDisplay, setLocale, t, useRegistry, useT, type Display, type LocalField, type LocaleChoice, type SettingsNeed } from "@harnix/react";

import type { App, ThemeChoice } from "./app.ts";
import { APPS_LIST } from "./constants.ts";
import { Body } from "./dialogs.tsx";
import { packagesOf } from "./inline/index.tsx";
import { PageFrames } from "./surfaces/status.tsx";
import { ShortcutsSection } from "./shortcuts.tsx";

let active = "general";

export function openSettings(app: App, section?: string): void {
  // A block drawn within one of the shell's sections opens that section.
  if (section) active = app.registry.at("settings.section").find((s) => s.id === section && s.within)?.within ?? section;
  // Opened again while it is on top (`host.settings.open` from a section's frame), it is drawn anew in place.
  app.openModal({ title: t("settings.title"), wide: true, key: "settings", content: <Settings app={app} /> });
}

/** The settings at the section that covers `need` (`settings.section`'s `covers`); at the panel's
 *  first when none does. */
export function openSettingsFor(app: App, need: SettingsNeed): void {
  openSettings(app, app.registry.at("settings.section").find((s) => s.covers?.includes(need))?.id ?? settingsSections(app)[0]);
}

/** The registered sections listed in the nav: not the ones drawn within a section of the shell's. */
function listed<T extends { within?: string }>(sections: T[]): T[] {
  return sections.filter((s) => !s.within);
}

/** The shell's own sections, around the registered ones. */
function ownSections(app: App) {
  const section = (id: string, label: string, render: () => ReactNode) => ({ id, label: () => t(label), render, owner: "shell" });
  return {
    first: [section("general", "settings.nav.general", () => <General app={app} />), section("shortcuts", "settings.nav.shortcuts", () => <ShortcutsSection app={app} />)],
    last: [section("diagnostics", "settings.nav.diagnostics", () => <Diagnostics app={app} />), section("about", "settings.nav.about", () => <About app={app} />)],
  };
}

/** Every section's id, in the panel's order, then the blocks drawn within one: what
 *  `host.settings.open` may name. */
export function settingsSections(app: App): string[] {
  const own = ownSections(app);
  const registered = app.registry.at("settings.section");
  return [...own.first, ...listed(registered), ...own.last, ...registered.filter((s) => s.within)].map((s) => s.id);
}

/** The nav's groups: what is this person's, what is the engine's and its models', then the extensions and the diagnostics. */
type NavGroup = "personal" | "engine" | "extensions";
const PERSONAL = new Set(["general", "shortcuts", "privacy", "devices"]);
const ENGINE = new Set(["engine", "scenes", "models", "task-models", "permissions", "sandbox", "network", "advanced"]);
const GROUPS: NavGroup[] = ["personal", "engine", "extensions"];

/** The group a section is listed under; a section an extension registered is the extensions'. */
export function navGroupOf(id: string): NavGroup {
  return PERSONAL.has(id) ? "personal" : ENGINE.has(id) ? "engine" : "extensions";
}

function Settings({ app }: { app: App }) {
  const t = useT();
  const registry = useRegistry(app.registry);
  const [current, setCurrent] = useState(active);
  const [version, setVersion] = useState(0);
  const [query, setQuery] = useState("");
  const nav = useRef<HTMLDivElement>(null);
  const own = ownSections(app);
  const sections = [...own.first, ...listed(registry.at("settings.section")), ...own.last];
  const section = sections.find((s) => s.id === current) ?? sections[0];
  const needle = query.trim().toLowerCase();
  const shown = needle ? sections.filter((s) => s.label().toLowerCase().includes(needle) || s.id.toLowerCase().includes(needle)) : sections;
  const onNavKey = (event: ReactKeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const items = [...(nav.current?.querySelectorAll<HTMLElement>(".nav-item") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    event.preventDefault();
    items[Math.max(0, Math.min(items.length - 1, at + (event.key === "ArrowDown" ? 1 : -1)))]?.focus();
  };
  return (
    <SettingsReload version={version} reload={() => setVersion((v) => v + 1)}>
      <Body>
        <div className="settings-body">
          <div className="settings-nav" data-testid="settings-nav" ref={nav} onKeyDown={onNavKey}>
            <input
              type="search"
              className="settings-search"
              data-testid="settings-search"
              placeholder={t("settings.search")}
              aria-label={t("settings.search")}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            {GROUPS.map((group) => {
              const items = shown.filter((s) => navGroupOf(s.id) === group);
              if (!items.length) return null;
              return (
                <div key={group} className="nav-group" role="group" aria-label={t(`settings.group.${group}`)} data-group={group}>
                  <div className="nav-group-title">{t(`settings.group.${group}`)}</div>
                  {items.map((s) => (
                    <button
                      type="button"
                      key={s.id}
                      data-section={s.id}
                      data-state={s.id === section?.id ? "current" : undefined}
                      // The panel opens with the focus on the section it was asked for.
                      data-autofocus={s.id === section?.id ? "" : undefined}
                      className={`nav-item${s.id === section?.id ? " on" : ""}`}
                      onClick={() => {
                        active = s.id;
                        setCurrent(s.id);
                      }}
                    >
                      {s.label()}
                    </button>
                  ))}
                </div>
              );
            })}
            {shown.length ? null : (
              <div className="nav-none" data-testid="settings-search-none">
                {t("settings.search.none")}
              </div>
            )}
          </div>
          <div className="settings-page" data-testid="settings-page" key={`${section?.id}-${version}`}>
            {section ? (
              <Contributed registry={registry} point="settings.section" contribution={section}>
                {section.render()}
              </Contributed>
            ) : (
              <div className="empty">{t("details.noPanel")}</div>
            )}
          </div>
        </div>
      </Body>
    </SettingsReload>
  );
}

/* ── the sections ───────────────────────────────────────────────────── */

/**
 * This browser's preferences, drawn from their declarations like any section's fields: the theme
 * the shell applies, the language. Kept here, not in the engine's settings; more come the same way
 * (a row each).
 */
function preferences(app: App) {
  return localFieldStore(
    [
      {
        key: "theme",
        type: "select",
        label: "settings.theme",
        hint: "settings.themeHint",
        options: ["auto", "light", "dark"],
        optionLabels: { auto: "settings.theme.auto", light: "settings.theme.light", dark: "settings.theme.dark" },
        default: "auto",
        get: () => app.snapshot.theme,
        set: (value) => app.setTheme(value as ThemeChoice),
      },
      {
        key: "language",
        type: "select",
        label: "settings.language",
        hint: "settings.languageHint",
        options: ["auto", "zh-CN", "en"],
        optionLabels: { auto: "settings.language.auto", "zh-CN": "settings.language.zh-CN", en: "settings.language.en" },
        default: "auto",
        get: () => localeChoice(),
        set: (value) => setLocale(value as LocaleChoice),
      },
    ],
    { prefix: "harnix.pref.shell." },
  );
}

/** A display preference: kept by the display module, which the chat components read. */
function shown<K extends keyof Display>(key: K, rest: Omit<LocalField, "key" | "get" | "set" | "default">): LocalField {
  return {
    key,
    default: DISPLAY_DEFAULTS[key],
    get: () => display()[key],
    set: (value: unknown) => setDisplay({ [key]: value } as Partial<Display>),
    ...rest,
  };
}

const options = (prefix: string, ids: string[]) => ({
  options: ids,
  optionLabels: Object.fromEntries(ids.map((id) => [id, `${prefix}.${id}`])),
});

/**
 * How this browser draws the conversation, as rows of their own like the preferences above.
 */
function displayPreferences() {
  return localFieldStore(
    [
      // general & display
      shown("fontSize", { type: "number", label: "settings.display.fontSize", hint: "settings.display.fontSizeHint", ...FONT_SIZE_RANGE }),
      shown("fontBody", { type: "text", label: "settings.display.fontBody", hint: "settings.display.fontHint" }),
      shown("fontCode", { type: "text", label: "settings.display.fontCode", hint: "settings.display.fontHint" }),
      shown("toolsOpen", { type: "toggle", label: "settings.display.toolsOpen", hint: "settings.display.toolsOpenHint" }),
      shown("thinkingFolded", { type: "toggle", label: "settings.display.thinkingFolded", hint: "settings.display.thinkingFoldedHint" }),
      shown("usage", { type: "select", label: "settings.display.usage", hint: "settings.display.usageHint", ...options("settings.display.usage", ["none", "compact", "full"]) }),
      shown("links", { type: "select", label: "settings.display.links", hint: "settings.display.linksHint", ...options("settings.display.links", ["same", "new", "ask"]) }),
      shown("enter", { type: "select", label: "settings.display.enter", hint: "settings.display.enterHint", ...options("settings.display.enter", ["queue", "steer"]) }),
    ],
    { prefix: "harnix.pref.display." },
  );
}

function General({ app }: { app: App }) {
  const t = useT();
  const [store] = useState(() => preferences(app));
  const [shownStore] = useState(displayPreferences);
  return (
    <>
      <FieldForm title={t("settings.appearance")} store={store} />
      <FieldForm title={t("settings.display")} store={shownStore} />
      <PackagesMark app={app} />
    </>
  );
}

/**
 * Whether the left column marks the spaces extension packages brought: the mark is the shell's,
 * drawn for what `packages.list` says is installed, so the choice is here, where this page hosts
 * packages at all.
 */
function PackagesMark({ app }: { app: App }) {
  const t = useT();
  const watch = packagesOf(app);
  useSyncExternalStore(watch.subscribe, watch.getVersion);
  if (!app.snapshot.reachable.includes(APPS_LIST)) return null;
  return (
    <SettingsRow label={t("packages.mark")} hint={t("packages.markHint")}>
      <input type="checkbox" data-testid="packages-mark-toggle" checked={watch.marked()} onChange={(e) => watch.setMarked(e.target.checked)} />
    </SettingsRow>
  );
}

/** Every extension and whether it is enabled, as hello and `harnix.ui` say: which UI packages draw;
 *  and under it, what its frames on this page are doing. */
function Extensions({ app }: { app: App }) {
  const t = useT();
  const extensions = useSyncExternalStore(app.subscribe, () => app.snapshot.extensions);
  return (
    <>
      <h3>{t("diag.extensions")}</h3>
      <div className="kv-table" data-testid="extensions">
        {extensions.map((e) => (
          <Fragment key={e.id}>
            <div className="kv-row" data-extension={e.id} data-enabled={e.enabled}>
              <code>{e.id}</code>
              <span className="muted">{[e.carrier ?? "", e.trust, e.version ?? "", e.enabled ? "" : t("diag.extensionOff")].filter(Boolean).join(" · ")}</span>
            </div>
            <PageFrames ext={e.id} />
          </Fragment>
        ))}
      </div>
    </>
  );
}

/** The `health` block of `engine.daemon.doctor`: a status per check, `ok`, `degraded` or `failing`. */
export type DoctorHealth = { status?: string; checks?: { name: string; status?: string; summary?: string }[] };

/** One settings file the engine read: what in it is an old key or a value it dropped. */
export type DoctorTier = {
  tier: string;
  scene?: string;
  path?: string;
  renamed_keys?: { old: string; new: string }[];
  ignored_values?: { key: string; error?: string; origin?: string }[];
};

/** The lines a person needs after an upgrade, per settings file: keys renamed (the old one is no longer read) and values dropped. Files with neither are left out. */
export function tierProblems(tiers: DoctorTier[] | undefined): { id: string; label: string; path: string; lines: string[] }[] {
  return (tiers ?? []).flatMap((tier) => {
    const lines = [
      ...(tier.renamed_keys ?? []).map((k) => t("settings.doctorRenamed", { old: k.old, new: k.new })),
      ...(tier.ignored_values ?? []).map((v) => t("settings.doctorIgnored", { key: v.key, error: v.error ?? "" })),
    ];
    return lines.length ? [{ id: tier.scene ? `${tier.tier}:${tier.scene}` : tier.tier, label: tier.scene ? `${tier.tier} (${tier.scene})` : tier.tier, path: tier.path ?? "", lines }] : [];
  });
}

/** A degraded check is a warning, not a failure; a status this build does not know reads as a failure. */
export function healthTone(status: string | undefined): "ok" | "warn" | "err" {
  return status === "ok" ? "ok" : status === "degraded" ? "warn" : "err";
}

const OVERALL = { ok: "settings.doctorOk", warn: "settings.doctorDegraded", err: "settings.doctorFailed" } as const;
const EACH = { ok: "settings.checkPass", warn: "settings.checkWarn", err: "settings.checkFail" } as const;

export function Diagnostics({ app }: { app: App }) {
  const t = useT();
  const registry = useRegistry(app.registry);
  const [report, setReport] = useState<{ running: true } | { error: string } | { health?: DoctorHealth; settings_tiers?: DoctorTier[] } | null>(null);
  const [bundle, setBundle] = useState<string | null>(null);
  const refused = registry.refusals();
  return (
    <>
      <SettingsSection title={t("settings.engine")} load={() => app.call<{ version?: string; uptime_secs?: number; sessions?: number }>("engine.daemon.status", {})}>
        {(data) => (
          <>
            <SettingsRow label={t("settings.version")}>
              <SettingsValue>{data.version || t("common.none")}</SettingsValue>
            </SettingsRow>
            <SettingsRow label={t("settings.uptime")}>
              <SettingsValue>{t("settings.uptimeValue", { minutes: Math.round((data.uptime_secs ?? 0) / 60) })}</SettingsValue>
            </SettingsRow>
            <SettingsRow label={t("settings.sessionCount")}>
              <SettingsValue>{String(data.sessions ?? "—")}</SettingsValue>
            </SettingsRow>
            <SettingsRow label={t("settings.activeScenes")}>
              <SettingsValue>{(app.snapshot.hello?.engine?.active_scenes ?? []).join(" · ") || t("common.none")}</SettingsValue>
            </SettingsRow>
          </>
        )}
      </SettingsSection>
      <RuntimeModules app={app} />
      <Extensions app={app} />
      <h3>{t("settings.contributions")}</h3>
      {!refused.length ? (
        <div className="hint">{t("contrib.noneRefused")}</div>
      ) : (
        refused.map((entry, i) => (
          <SettingsRow key={i} label={t("contrib.refusedAt", { point: entry.point })} hint={entry.id ? `${entry.id} — ${entry.reason}` : entry.reason}>
            <SettingsValue>{entry.owner}</SettingsValue>
          </SettingsRow>
        ))
      )}
      <h3>{t("settings.doctor")}</h3>
      <button
        type="button"
        className="btn sm outline"
        onClick={() => {
          setReport({ running: true });
          app
            .call<{ health?: DoctorHealth; settings_tiers?: DoctorTier[] }>("engine.daemon.doctor", {})
            .then(setReport)
            .catch((e: unknown) => setReport({ error: errorText(e) }));
        }}
      >
        <Glyph name="refresh" className="glyph" />
        {t("settings.doctorRun")}
      </button>
      <button
        type="button"
        className="btn sm outline"
        data-testid="diagnostics-bundle"
        onClick={() => {
          // The skeleton's bundle names no engine or extension method; this page brings those parts
          // and the bundle reduces them with the rest. A part the caller may not read says why.
          const part = (method: string) =>
            app.call<unknown>(method, {}).catch((e: unknown) => ({ unavailable: errorText(e) }));
          Promise.all([part("engine.daemon.doctor"), part("packages.list")])
            .then(([doctor, packages]) =>
              app.call("harnix.diagnostics.bundle", { attached: { doctor, packages } }),
            )
            .then((bundle) => {
              const url = URL.createObjectURL(new Blob([JSON.stringify(bundle, null, 2)], { type: "application/json" }));
              const link = document.createElement("a");
              link.href = url;
              link.download = `diagnostics-${new Date().toISOString().replace(/[:.]/g, "-")}.json`;
              link.click();
              setTimeout(() => URL.revokeObjectURL(url), 1000);
              setBundle(null);
            })
            .catch((e: unknown) => setBundle(errorText(e)));
        }}
      >
        <Glyph name="download" className="glyph" />
        {t("settings.bundle")}
      </button>
      {bundle ? <div className="hint err">{bundle}</div> : null}
      <div className="hint">{t("settings.bundleHint")}</div>
      {report && "running" in report ? <div className="hint">{t("common.running")}</div> : null}
      {report && "error" in report ? <div className="hint err">{report.error}</div> : null}
      {report && "health" in report ? (
        <>
          <div className="hint">{t(OVERALL[healthTone(report.health?.status)])}</div>
          {(report.health?.checks ?? []).map((check) => (
            <SettingsRow key={check.name} label={check.name} hint={check.summary ?? ""}>
              <SettingsValue tone={healthTone(check.status)}>{t(EACH[healthTone(check.status)])}</SettingsValue>
            </SettingsRow>
          ))}
          {tierProblems(report.settings_tiers).map((tier) => (
            <SettingsRow key={tier.id} label={t("settings.doctorTier", { tier: tier.label })} hint={tier.path}>
              <div data-testid="doctor-tier" data-tier={tier.id}>
                {tier.lines.map((line) => (
                  <div key={line}>
                    <code>{line}</code>
                  </div>
                ))}
              </div>
            </SettingsRow>
          ))}
        </>
      ) : null}
      {registry
        .at("settings.section")
        .filter((s) => s.within === "diagnostics")
        .map((block) => (
          <section key={`${block.owner}/${block.id}`} className="settings-within" data-testid="settings-within" data-section={block.id}>
            <Contributed registry={registry} point="settings.section" contribution={block}>
              <WithinBlock title={() => block.label()} body={() => block.render()} />
            </Contributed>
          </section>
        ))}
    </>
  );
}

/** A block's title and body are called inside its guard: one that throws costs that block, not the section. */
function WithinBlock({ title, body }: { title: () => string; body: () => ReactNode }) {
  return (
    <>
      <h3>{title()}</h3>
      {body()}
    </>
  );
}

/**
 * How installed packages reach the interface (concept §5.8): the contribution API this shell
 * speaks, whether runtime modules load at all, the import map they resolve `react` and
 * `@harnix/react` through and the CSP line that admits it. What each plugin's entry became is the
 * plugins section's.
 */
function RuntimeModules({ app }: { app: App }) {
  const t = useT();
  const hello = app.snapshot.hello;
  const on = hello?.shell?.runtime_modules !== false;
  const map = document.querySelector('script[type="importmap"]')?.textContent ?? "";
  let imports: Record<string, string> = {};
  try {
    imports = (JSON.parse(map) as { imports?: Record<string, string> }).imports ?? {};
  } catch {
    /* no import map: a page built without one */
  }
  const [csp, setCsp] = useState<string | null>(null);
  useEffect(() => {
    void fetch(location.pathname, { credentials: "same-origin" })
      .then((r) => setCsp(r.headers.get("content-security-policy")))
      .catch(() => setCsp(null));
  }, []);
  return (
    <>
      <h3>{t("diag.runtimeModules")}</h3>
      <SettingsRow label={t("diag.contribApi")} hint={t("diag.contribApiHint")}>
        <SettingsValue>{`v${hello?.contrib_api_version ?? "?"}`}</SettingsValue>
      </SettingsRow>
      <SettingsRow label="[ui] runtime_modules" hint={t("diag.runtimeHint")}>
        <SettingsValue tone={on ? "ok" : undefined}>{on ? "true" : "false"}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("diag.importMap")} hint={t("diag.importMapHint")} />
      <div className="kv-table" data-testid="import-map">
        {Object.entries(imports).map(([name, path]) => (
          <div key={name} className="kv-row">
            <code>{name}</code>
            <span className="muted">{path}</span>
          </div>
        ))}
      </div>
      <SettingsRow label="Content-Security-Policy" hint={t("diag.cspHint")} />
      {csp ? <pre className="hx-pre" data-testid="csp">{csp}</pre> : null}
    </>
  );
}

function About({ app }: { app: App }) {
  const t = useT();
  const shell = app.snapshot.hello?.shell;
  const hello = (app.snapshot.hello ?? {}) as Record<string, unknown> & { limits?: Record<string, number>; engine?: Record<string, unknown> };
  const limits = hello.limits ?? {};
  const mb = (n: number | undefined) => t("settings.megabytes", { size: Math.round((n ?? 0) / 1048576) });
  return (
    <>
      <h3>{t("settings.about")}</h3>
      <SettingsRow label={t("about.product")}>
        <SettingsValue>{shell?.brand?.name || t("app.title")}</SettingsValue>
      </SettingsRow>
      <SettingsRow label="product_id" hint={t("about.productIdHint")}>
        <SettingsValue>{shell?.brand?.product_id ?? "harnix"}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.protocolVersion")}>
        <SettingsValue>{String(hello.protocol_version ?? "—")}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.cwd")}>
        <SettingsValue>{String(hello.cwd ?? t("common.none"))}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.attaDir")} hint={t("settings.attaDirHint")}>
        <SettingsValue>{String(hello.engine?.data_root ?? t("common.none"))}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.projectsDir")} hint={t("settings.projectsDirHint")}>
        <SettingsValue>{String(shell?.projects_dir ?? t("common.none"))}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.stateDir")} hint={t("settings.stateDirHint")}>
        <SettingsValue>{String(shell?.state_dir ?? t("common.none"))}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.frameLimit")}>
        <SettingsValue>{mb(limits.max_frame_bytes)}</SettingsValue>
      </SettingsRow>
      <SettingsRow label={t("settings.uploadLimit")}>
        <SettingsValue>{mb(limits.max_upload_bytes)}</SettingsValue>
      </SettingsRow>
    </>
  );
}
