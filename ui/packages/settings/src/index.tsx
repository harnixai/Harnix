/**
 * @harnix/settings — the settings sections for the engine (the `settings` extension's interface):
 * its defaults, the scenes, the model providers and the models by task, the MCP servers, the
 * permissions, the sandbox and the network, privacy, and the advanced values it only shows.
 *
 * Engine settings are drawn from the fields `settings.describe` declares and written to a tier's
 * settings.json through `settings.write`, against the revision they were read at; the value a row
 * shows is the engine's own for the open (project, scene), and it says when the project tier wrote
 * one the engine does not use (an untrusted project can only tighten). A field's `section` is
 * which of the sections below draws it. Providers go through `settings.setProvider`, the only path
 * credentials take from the interface, and a key goes to the product's store, not the engine's
 * settings: the page is only told whether one is saved, never what it is.
 * MCP servers go through `settings.mcp.*` (`./mcp.tsx`), with the same rule for their values.
 *
 * And the first run's model step on the empty page (`home.card`): drawn while no model is
 * configured, with the way to these sections.
 */

import { useEffect, useState, type ReactNode } from "react";
import { errorText, modelConfigured, type Hello } from "@harnix/core";
import { FieldForm, Glyph, SettingsRow, SettingsSection, SettingsValue, SetupStep, onLocaleChoice, setupStepDismissed, t, useHello, useSetupStep, useSettingsReload, useT, type FieldDoc, type FieldStore, type HostApi, type Registry, type LocaleChoice, type SettingsNeed } from "@harnix/react";

import { writeFailed } from "./errors.ts";
import { ExtensionsSection, definePoints } from "./extensions.tsx";
import { Mcp } from "./mcp.tsx";
import { forgetModels, modelLister } from "./models.ts";

export { GROUP as EXTENSION_GROUP, INSTALLER as EXTENSION_INSTALLER, type ExtensionGroup, type ExtensionInstaller } from "./extensions.tsx";
export { givenOf, mcpState, signIn } from "./mcp.tsx";
export { modelIds, modelLister } from "./models.ts";
export { settingsError } from "./errors.ts";

/** The backend extension this is the interface of. */
export const extension = "settings";

/** The first-run step this package owns. */
export const MODEL_STEP = "settings.setup.model";

/** The sections, at `settings.section`, in this order. */
export function register(r: Registry, host: HostApi): void {
  const section = (id: string, label: string, render: () => ReactNode, covers?: SettingsNeed[]) =>
    r.register("settings.section", { id, label: () => t(label), render, ...(covers ? { covers } : {}) }, extension);
  section("engine", "settings.engineDefaults", () => <EngineSettings host={host} section="engine" />);
  section("scenes", "settings.nav.scenes", () => <Scenes host={host} />);
  // Where the shell sends a reader when a turn has no model to go to.
  section("models", "settings.nav.models", () => <Models host={host} />, ["models"]);
  section("task-models", "settings.nav.taskModels", () => <EngineSettings host={host} section="task-models" title="settings.taskModels" />);
  section("mcp", "settings.nav.mcp", () => <McpSection host={host} />);
  // Every extension in one list: other packages fill its groups and installers.
  definePoints(r);
  section("extensions", "settings.nav.extensions", () => <ExtensionsSection host={host} registry={r} />);
  // permissions, sandbox, network
  section("permissions", "settings.nav.permissions", () => <EngineSettings host={host} section="permissions" title="settings.nav.permissions" />);
  section("sandbox", "settings.nav.sandbox", () => <EngineSettings host={host} section="sandbox" title="settings.nav.sandbox" />);
  section("network", "settings.nav.network", () => <Network host={host} />);
  // privacy & advanced
  section("privacy", "settings.nav.privacy", () => <Privacy host={host} />);
  section("advanced", "settings.nav.advanced", () => <Advanced host={host} />);
  followLanguage(host);
  // First of the first-run steps: nothing runs without a model.
  r.register("home.card", { id: MODEL_STEP, order: 10, render: () => <ModelStep host={host} /> }, extension);
}

let unfollow: (() => void) | null = null;

/**
 * The language chosen in the shell's general section is the engine's too (`prompt.language`, the global
 * tier): what it answers in follows what the interface speaks. `auto` gives the setting back.
 */
function followLanguage(host: HostApi): void {
  unfollow?.();
  unfollow = onLocaleChoice((choice: LocaleChoice) => {
    host
      .call("settings.write", { tier: "global", changes: { "prompt.language": choice === "auto" ? null : choice } })
      .catch((e: unknown) => host.shell.notice(writeFailed(e), "error"));
  });
}

/* ── first run ────────────────────────────────────────────────────────── */

/** The model a new session runs on, as hello says: the default provider's, else the engine's. */
function modelOf(engine: Hello["engine"]): string | null {
  const providers = engine.providers;
  const chosen = providers?.default_provider ? providers.providers?.[providers.default_provider] : undefined;
  return chosen?.default_model || (typeof engine.model === "string" ? engine.model : null);
}

/**
 * Whether a turn has a model to go to, read from hello when the card is drawn and again each time a
 * dialog closes (the settings panel is where one is set up): done once it has.
 */
export function ModelStep({ host }: { host: HostApi }) {
  const t = useT();
  const [engine, setEngine] = useState<Hello["engine"] | null>(null);
  useEffect(() => {
    if (setupStepDismissed(MODEL_STEP)) return;
    let alive = true;
    const read = () =>
      host
        .call<Hello>("harnix.hello", {})
        .then((hello) => {
          if (alive && hello?.engine) setEngine(hello.engine);
        })
        .catch(() => undefined);
    void read();
    const off = host.modal.onChange((open) => {
      if (!open) void read();
    });
    return () => {
      alive = false;
      off();
    };
  }, [host]);
  const state = useSetupStep(MODEL_STEP, engine ? modelConfigured(engine) : null);
  const model = engine ? modelOf(engine) : null;
  return (
    <SetupStep
      id={MODEL_STEP}
      state={state}
      icon="key"
      title={t("setup.model.title")}
      actions={
        state === "todo" ? (
          <button type="button" className="btn sm primary" data-testid="setup-model-open" onClick={() => host.settings.open("models")}>
            {t("setup.model.action")}
          </button>
        ) : null
      }
    >
      {state === "todo" ? t("setup.model.todo") : model ? t("setup.model.done", { model }) : t("setup.model.doneBare")}
    </SetupStep>
  );
}

/* ── pieces ───────────────────────────────────────────────────────────── */

function Select({ options, value, onChange, testId }: { options: [string, string][]; value: string; onChange: (v: string) => void; testId?: string }) {
  return (
    <select value={value} data-testid={testId} onChange={(e) => onChange(e.target.value)}>
      {options.map(([key, text]) => (
        <option key={key} value={key}>
          {text}
        </option>
      ))}
    </select>
  );
}

interface Described extends FieldDoc {
  paths?: Record<string, string>;
  providers?: {
    providers?: ProviderEntry[];
    /** The routing order: the first is the default provider. */
    order?: string[];
  };
}

/** A provider as `settings.describe` lists it: the engine's own entry, and whether the product holds a key. */
interface ProviderEntry {
  id: string;
  vendor?: string | null;
  api?: string | null;
  base_url?: string | null;
  api_key_env?: string | null;
  models?: ModelEntry[];
  tiers?: { strong?: string | null; balanced?: string | null; fast?: string | null } | null;
  quota?: { day?: number | null; week?: number | null; month?: number | null } | null;
  /** Whether the engine can get a key for it now, from the product's store or the variable named. */
  credential_present?: boolean;
  /** Whether the product's store holds a key for it. Never the key. */
  key_saved?: boolean;
  /** The engine's own `anthropic`, which no settings file defines. */
  builtin?: boolean;
}

let tier = "global";

/** A provider's `models` entry: a model's id, or an object with its id and what the engine knows of it. */
type ModelEntry = string | ({ id: string } & Record<string, unknown>);

const modelId = (m: ModelEntry): string => (typeof m === "string" ? m : m.id);

/** What a write is about: the open session's scene and project, else the engine's first active
 *  scene and no project. */
function where(host: HostApi, hello: Hello | null): { scene?: string; project_root: string | null } {
  const session = host.session.current() ? host.session.context()?.session : null;
  const scene = typeof session?.scene === "string" ? session.scene : undefined;
  const root = typeof session?.project_root === "string" ? session.project_root : null;
  return { scene: scene ?? hello?.engine?.active_scenes?.[0], project_root: root };
}

/** The engine's settings as a field store: read for (scene, project), written into one tier. */
export function engineStore(host: HostApi, request: { scene?: string; project_root: string | null }, tier: string): FieldStore<Described> {
  return {
    load: () => host.call<Described>("settings.describe", request),
    save: (changes, revision) => host.call("settings.write", { ...request, tier, changes, ...(revision ? { revision } : {}) }),
  };
}

/** The settings file of each tier, and a way to it: the path to copy, to open where the person's
 *  own editor and file manager are. Nothing here reveals a file itself. */
function SettingsFiles({ paths, name }: { paths: Record<string, string | null | undefined>; name: (tier: string) => string }) {
  const t = useT();
  const [copied, setCopied] = useState<string | null>(null);
  const copy = (id: string, path: string) => {
    const clip = typeof navigator !== "undefined" ? navigator.clipboard : undefined;
    if (!clip) return;
    clip.writeText(path).then(
      () => {
        setCopied(id);
        setTimeout(() => setCopied((now) => (now === id ? null : now)), 1200);
      },
      () => undefined,
    );
  };
  return (
    <>
      {(["global", "scene", "project"] as const)
        .filter((id) => paths[id])
        .map((id) => (
          <SettingsRow key={id} setting={`file-${id}`} label={t("settings.file", { tier: name(id) })} hint={<code data-testid={`settings-file-${id}`}>{paths[id]}</code>}>
            <button type="button" className="btn sm outline" data-testid={`settings-file-copy-${id}`} onClick={() => copy(id, paths[id]!)}>
              {copied === id ? t("settings.fileCopied") : t("settings.fileCopy")}
            </button>
          </SettingsRow>
        ))}
    </>
  );
}

/** The engine's fields of one section, with the tier they are written to; headed `title` (a text
 *  key). `only` fixes the tier: what the section's fields are written in, for fields only one tier
 *  may have. */
function EngineSettings({ host, section, title = "settings.engineDefaults", only }: { host: HostApi; section: string; title?: string; only?: string }) {
  const t = useT();
  const reload = useSettingsReload();
  const hello = useHello();
  const request = where(host, hello);
  const [chosen, setSelected] = useState(tier);
  const selected = only ?? chosen;
  const name = (id: string) => t(`settings.tier.${id}`, { scene: request.scene });
  // The export endpoint does nothing in a build without the engine's `otel` feature.
  const unavailable = hello && !(hello.engine?.features ?? []).includes("otel") ? { "telemetry.otlp_endpoint": "settings.unavailable.telemetry.otlp_endpoint" } : undefined;
  return (
    <FieldForm<Described>
      unavailable={unavailable}
      title={t(title)}
      store={engineStore(host, request, selected)}
      section={section}
      tier={selected}
      tierName={name}
      listModels={modelLister(host, request)}
      header={(data) => {
        const paths = data.paths ?? {};
        const tiers = (["global", "scene", "project"] as const).filter((id) => paths[id]).map((id) => [id, name(id)] as [string, string]);
        return (
          <>
            {only ? null : (
              <SettingsRow label={t("settings.tier")} hint={paths[selected] ?? ""}>
                <Select
                  testId="settings-tier"
                  options={tiers}
                  value={selected}
                  onChange={(value) => {
                    tier = value;
                    setSelected(value);
                  }}
                />
              </SettingsRow>
            )}
            {section === "engine" || only ? <SettingsFiles paths={only ? { [only]: paths[only] } : paths} name={name} /> : null}
          </>
        );
      }}
      onSaved={(_, data) => {
        host.shell.notice(t("settings.written", { path: data?.paths?.[selected] }));
        reload();
      }}
      onFailed={(e) => host.shell.notice(writeFailed(e), "error")}
    />
  );
}

/* ── network and web ──────────────────────────────────────────────────── */

/** The engine's own proxy and the domains WebFetch may reach; which tier of model searches and reads
 *  the web is a task, set with the others in "models by task". */
function Network({ host }: { host: HostApi }) {
  const t = useT();
  return (
    <>
      <EngineSettings host={host} section="network" title="settings.nav.network" />
      <SettingsRow setting="web-routes" label={t("settings.webRoutes")}>
        <button type="button" className="btn sm outline" data-testid="settings-web-routes" onClick={() => host.settings.open("task-models")}>
          {t("settings.webRoutesOpen")}
        </button>
      </SettingsRow>
    </>
  );
}

/* ── privacy & advanced ───────────────────────────────────────────────── */

/** Telemetry: what is recorded and where, said plainly, then the switch (global tier only). */
function Privacy({ host }: { host: HostApi }) {
  const t = useT();
  return (
    <>
      <h3>{t("settings.privacy")}</h3>
      <div className="callout" data-testid="privacy-explain">
        <Glyph name="key" className="glyph" />
        <span>{t("settings.privacyExplain")}</span>
      </div>
      <EngineSettings host={host} section="privacy" only="global" />
    </>
  );
}

/** What the engine runs with for compaction, execution, hooks, teams and checkpoints, and which
 *  tier says so; the file to edit is named, and nothing here writes it. */
function Advanced({ host }: { host: HostApi }) {
  const t = useT();
  const hello = useHello();
  const request = where(host, hello);
  const name = (id: string) => t(`settings.tier.${id}`, { scene: request.scene });
  return (
    <SettingsSection title={t("settings.nav.advanced")} load={() => host.call<Described>("settings.describe", request)}>
      {(data) => {
        const paths = data.paths ?? {};
        return (
          <div data-testid="advanced">
            <div className="hint">{t("settings.advancedHint")}</div>
            {(data.fields ?? [])
              .filter((field) => field.section === "advanced")
              .map((field) => {
                const value = field.effective;
                const empty = value === null || value === undefined || (typeof value === "object" && !Object.keys(value as object).length);
                return (
                  <SettingsRow
                    key={field.key}
                    setting={field.key}
                    label={t(field.label ?? `settings.field.${field.key}`)}
                    hint={field.source ? t("settings.sourceTier", { tier: name(field.source) }) : t("settings.advancedDefault")}
                  >
                    <code data-testid={`settings-${field.key}`} data-source={field.source ?? ""}>
                      {empty ? t("settings.advancedUnset") : JSON.stringify(value)}
                    </code>
                  </SettingsRow>
                );
              })}
            <SettingsFiles paths={paths} name={name} />
          </div>
        );
      }}
    </SettingsSection>
  );
}

/* ── the sections ─────────────────────────────────────────────────────── */

function Scenes({ host }: { host: HostApi }) {
  const t = useT();
  return (
    <SettingsSection
      title={t("settings.scenes")}
      load={() =>
        host.call<{ scenes?: { scene: string; name?: string; active?: boolean; sessions?: number; capabilities?: { requires_project?: boolean; supports_team?: boolean } }[] }>(
          "engine.scene.list",
          {},
        )
      }
    >
      {(data) =>
        (data.scenes ?? []).map((scene) => {
          const caps = scene.capabilities ?? {};
          return (
            <SettingsRow
              key={scene.scene}
              label={`${scene.name || scene.scene} · ${scene.scene}`}
              hint={[
                caps.requires_project ? t("settings.sceneNeedsProject") : t("settings.sceneNoProject"),
                caps.supports_team ? t("settings.sceneSupportsTeam") : null,
                t("settings.sceneSessions", { count: scene.sessions ?? 0 }),
              ]
                .filter(Boolean)
                .join(" · ")}
            >
              {scene.active ? (
                <SettingsValue tone="ok">{t("settings.sceneActive")}</SettingsValue>
              ) : (
                <button
                  type="button"
                  className="btn sm outline"
                  onClick={() =>
                    host
                      .call("engine.scene.activate", { scene: scene.scene })
                      .then(() => {
                        host.shell.notice(t("settings.sceneActivated", { scene: scene.scene }));
                      })
                      .catch((e: unknown) => host.shell.notice(errorText(e), "error"))
                  }
                >
                  {t("settings.sceneActivate")}
                </button>
              )}
            </SettingsRow>
          );
        })
      }
    </SettingsSection>
  );
}

/**
 * The model providers: as many as wanted, each an Anthropic or OpenAI-compatible API, one of them the
 * default. Added and edited in place, so the panel stays the panel; written to the global tier.
 */
function Models({ host }: { host: HostApi }) {
  const t = useT();
  const reload = useSettingsReload();
  const hello = useHello();
  const [editing, setEditing] = useState<string | null>(null);
  const request = where(host, hello);
  // The shell reads the providers again when the panel closes: the composer's model menu follows.
  const saved = () => {
    setEditing(null);
    forgetModels(host);
    reload();
  };
  return (
    <>
      <SettingsSection title={t("settings.providers")} load={() => host.call<Described>("settings.describe", request)}>
        {(data) => {
          const providers = data.providers?.providers ?? [];
          const fallback = data.providers?.order?.[0] ?? providers[0]?.id ?? null;
          const names = providers.map((p) => p.id);
          // None the engine has a key for: the built-in one is listed whether or not it has one.
          const keyed = providers.some((p) => p.credential_present === true || p.key_saved === true);
          return (
            <div className="providers" data-testid="providers">
              {!keyed ? (
                <div className={`callout${hello?.engine?.has_credentials === true ? "" : " warn"}`} data-testid="providers-none">
                  <Glyph name="key" className="glyph" />
                  <span>{hello?.engine?.has_credentials === true ? t("settings.providersEnv") : t("settings.providersNone")}</span>
                </div>
              ) : null}
              {providers.map((provider) =>
                editing === provider.id ? (
                  <ProviderForm key={provider.id} host={host} id={provider.id} provider={provider} isDefault={fallback === provider.id} where={request} onDone={saved} onCancel={() => setEditing(null)} />
                ) : (
                  <ProviderCard key={provider.id} host={host} id={provider.id} provider={provider} isDefault={fallback === provider.id} onEdit={() => setEditing(provider.id)} onChanged={saved} />
                ),
              )}
              {editing === "" ? (
                <ProviderForm host={host} id="" provider={{ id: "" }} isDefault={!names.length} where={request} onDone={saved} onCancel={() => setEditing(null)} />
              ) : (
                <button type="button" className="btn sm outline add-provider" data-testid="provider-add" onClick={() => setEditing("")}>
                  <Glyph name="plus" className="glyph" />
                  {t("settings.providerAdd")}
                </button>
              )}
              <div className="hint">{t("settings.providerHint")}</div>
            </div>
          );
        }}
      </SettingsSection>
      <EngineSettings host={host} section="models" title="settings.modelDefaults" />
    </>
  );
}

const API_TYPES = [
  { id: "anthropic", label: "settings.apiTypeAnthropic", url: "https://api.anthropic.com", model: "claude-sonnet-4-6" },
  { id: "openai_chat", label: "settings.apiTypeOpenai", url: "https://api.openai.com/v1", model: "gpt-4.1" },
  { id: "openai_responses", label: "settings.apiTypeOpenaiResponses", url: "https://api.openai.com/v1", model: "gpt-4.1" },
];

/** What the engine tells a provider's endpoint apart by: how thinking is switched, whether
 *  reasoning is sent back, how effort is written. */
const VENDORS = ["anthropic", "openai", "deepseek", "qwen", "vllm", "sglang", "generic"];

/** The tiers of model a provider fills, `strong` first and the only one required. */
const TIERS = ["strong", "balanced", "fast"] as const;

/** The token limits per period a provider may have. */
const PERIODS = ["day", "week", "month"] as const;

interface ApiType {
  id: string;
  label: string;
  url: string;
  model: string;
}

/** A protocol the table does not know (a host's own, or written by hand): kept as it is, never turned into another one. */
function unknownType(id: string): ApiType {
  return { id, label: "", url: "", model: "" };
}

export function apiOf(provider: Pick<ProviderEntry, "api">): ApiType {
  if (!provider.api) return API_TYPES[0]!;
  return API_TYPES.find((x) => x.id === provider.api) ?? unknownType(provider.api);
}

function typeLabel(t: ReturnType<typeof useT>, type: ApiType): string {
  return type.label ? t(type.label) : t("settings.apiTypeUnknown", { type: type.id });
}

function ProviderCard({
  host,
  id,
  provider,
  isDefault,
  onEdit,
  onChanged,
}: {
  host: HostApi;
  id: string;
  provider: ProviderEntry;
  isDefault: boolean;
  onEdit: () => void;
  onChanged: () => void;
}) {
  const t = useT();
  const [confirming, setConfirming] = useState(false);
  const change = (params: Record<string, unknown>) =>
    host
      .call("settings.setProvider", { provider_id: id, ...params })
      .then(onChanged)
      .catch((e: unknown) => host.shell.notice(writeFailed(e), "error"));
  const models = [provider.tiers?.strong, provider.tiers?.balanced, provider.tiers?.fast, ...(provider.models ?? []).map(modelId)].filter((m, i, all): m is string => Boolean(m) && all.indexOf(m) === i);
  return (
    <div className={`provider-card${isDefault ? " default" : ""}`} data-provider={id} data-state={isDefault ? "default" : undefined}>
      <div className="pc-head">
        <span className="pc-name">{id}</span>
        <span className="pill">{typeLabel(t, apiOf(provider))}</span>
        {provider.builtin ? <span className="pill">{t("settings.providerBuiltin")}</span> : null}
        {isDefault ? <span className="pill acc">{t("settings.providerDefault")}</span> : null}
        <span className="sp" />
        <ProviderKey provider={provider} />
      </div>
      <div className="pc-meta">
        <span className="mono truncate">{provider.base_url || apiOf(provider).url}</span>
        {models.length ? <span className="truncate">{models.join(" · ")}</span> : null}
      </div>
      <div className="pc-actions">
        {!isDefault ? (
          <button type="button" className="btn sm ghost" data-testid="provider-default" onClick={() => void change({ default_provider: id })}>
            {t("settings.providerMakeDefault")}
          </button>
        ) : null}
        <button type="button" className="btn sm ghost" data-testid="provider-edit" onClick={onEdit}>
          {t("common.edit")}
        </button>
        {provider.builtin ? null : (
          <button
            type="button"
            className={`btn sm ${confirming ? "outline danger" : "ghost"}`}
            data-testid="provider-delete"
            title={confirming ? t("settings.providerDeleteConfirm", { id }) : undefined}
            onBlur={() => setConfirming(false)}
            onClick={() => (confirming ? void change({ delete: true }) : setConfirming(true))}
          >
            {confirming ? t("settings.providerDeleteConfirm", { id }) : t("common.delete")}
          </button>
        )}
      </div>
    </div>
  );
}

/**
 * Whether the engine has a key for a provider: detected or missing, as the engine says
 * (`credential_present`), with where it comes from — the one saved here, or the environment
 * variable it names. An engine that does not say is read from what is configured. A key itself is
 * never shown: there is nothing here that could.
 */
export function ProviderKey({ provider }: { provider: ProviderEntry }) {
  const t = useT();
  const saved = provider.key_saved === true;
  const source = saved ? t("settings.keyStoredHint") : provider.api_key_env ? t("settings.keyEnvHint", { name: provider.api_key_env }) : t("settings.keyNoneHint");
  if (provider.credential_present !== undefined) {
    const present = provider.credential_present;
    return (
      <span data-testid="provider-key" data-state={present ? "present" : "missing"} data-source={saved ? "stored" : provider.api_key_env ? "env" : "none"} title={source}>
        <SettingsValue tone={present ? "ok" : "err"}>{present ? t("settings.keyDetected") : t("settings.keyAbsent")}</SettingsValue>
      </span>
    );
  }
  if (saved) {
    return (
      <span data-testid="provider-key" data-state="stored">
        <SettingsValue tone="ok">{t("settings.keyMasked")}</SettingsValue>
      </span>
    );
  }
  if (provider.api_key_env) {
    return (
      <span data-testid="provider-key" data-state="env" title={t("settings.keyFromEnvHint", { name: provider.api_key_env })}>
        <SettingsValue tone="ok">{t("settings.keyFromEnv", { name: provider.api_key_env })}</SettingsValue>
      </span>
    );
  }
  return (
    <span data-testid="provider-key" data-state="missing">
      <SettingsValue tone="err">{t("settings.keyMissing")}</SettingsValue>
    </span>
  );
}

/** One row of a provider's models: its id, and what the engine is told of the model. */
type ModelRow = { id: string; max_output: string; context_window: string; rest: Record<string, unknown> };

/** A provider's `models` as rows to edit: an entry written as an object keeps the keys the page
 *  does not edit. */
export function modelRows(models: readonly ModelEntry[] | undefined): ModelRow[] {
  return (models ?? []).map((m) => {
    if (typeof m === "string") return { id: m, max_output: "", context_window: "", rest: {} };
    const { id, max_output, context_window, ...rest } = m;
    const n = (v: unknown) => (typeof v === "number" ? String(v) : "");
    return { id, max_output: n(max_output), context_window: n(context_window), rest };
  });
}

/** The rows as the engine takes them: a model with nothing said of it is its id alone. */
export function modelEntries(rows: readonly ModelRow[]): ModelEntry[] {
  const out: ModelEntry[] = [];
  const seen = new Set<string>();
  for (const row of rows) {
    const id = row.id.trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const whole = (text: string) => (/^\d+$/.test(text.trim()) && Number(text) > 0 ? Number(text) : undefined);
    const said: Record<string, unknown> = { ...row.rest };
    const maxOutput = whole(row.max_output);
    const window = whole(row.context_window);
    if (maxOutput !== undefined) said.max_output = maxOutput;
    else delete said.max_output;
    if (window !== undefined) said.context_window = window;
    else delete said.context_window;
    out.push(Object.keys(said).length ? { id, ...said } : id);
  }
  return out;
}

/** The text of a token limit as a whole number, if it is one. */
const whole = (text: string): number | undefined => (/^\d+$/.test(text.trim()) ? Number(text) : undefined);

/** Add (no id yet) or edit one provider — the only path credentials take from the interface. */
function ProviderForm({
  host,
  id,
  provider,
  isDefault,
  where: at,
  onDone,
  onCancel,
}: {
  host: HostApi;
  id: string;
  provider: ProviderEntry;
  isDefault: boolean;
  /** The (scene, project) the endpoint is asked through. */
  where: { scene?: string; project_root: string | null };
  onDone: () => void;
  onCancel: () => void;
}) {
  const t = useT();
  const [rows, setRows] = useState<ModelRow[]>(() => modelRows(provider.models));
  // What the endpoint serves: asked of a provider the engine already has, kept per provider.
  const [served, setServed] = useState<{ names: string[]; failed: boolean }>({ names: [], failed: false });
  const ask = (fresh: boolean) => {
    if (!id) return;
    modelLister(host, at)(id, fresh).then(
      (names) => setServed({ names, failed: false }),
      () => setServed({ names: [], failed: true }),
    );
  };
  useEffect(() => ask(false), [id]);
  const listId = `provider-models-${id || "new"}`;
  const [fields, setFields] = useState({
    provider_id: "",
    api: apiOf(provider).id,
    vendor: provider.vendor || "generic",
    base_url: provider.base_url ?? "",
    // Write-only: what is typed is sent, nothing is ever read back into it.
    api_key: "",
    api_key_env: provider.api_key_env ?? "",
    strong: provider.tiers?.strong ?? "",
    balanced: provider.tiers?.balanced ?? "",
    fast: provider.tiers?.fast ?? "",
    day: provider.quota?.day != null ? String(provider.quota.day) : "",
    week: provider.quota?.week != null ? String(provider.quota.week) : "",
    month: provider.quota?.month != null ? String(provider.quota.month) : "",
    make_default: isDefault,
  });
  // Asked for with the key's own button: the saved key is given up when the provider is.
  const [forgetKey, setForgetKey] = useState(false);
  const [saving, setSaving] = useState(false);
  const type = API_TYPES.find((x) => x.id === fields.api) ?? unknownType(fields.api);
  // A protocol the table lacks stays selectable as it is, so the other fields can be saved without turning it into another.
  const types = API_TYPES.some((x) => x.id === fields.api) ? API_TYPES : [...API_TYPES, type];
  const set = (key: keyof typeof fields, value: string | boolean) => setFields({ ...fields, [key]: value });
  const text = (key: "provider_id" | "base_url" | "api_key" | "api_key_env" | TierKey, label: string, placeholder?: string, hint?: string) => (
    <div className="field" key={key}>
      <label>{label}</label>
      <input
        type={key === "api_key" ? "password" : "text"}
        data-testid={`provider-${key}`}
        value={fields[key]}
        placeholder={placeholder}
        autoComplete="off"
        spellCheck={false}
        list={isTier(key) && served.names.length ? listId : undefined}
        onChange={(e) => set(key, e.target.value)}
      />
      {hint ? <div className="hint">{hint}</div> : null}
    </div>
  );
  const setRow = (i: number, row: Partial<ModelRow>) => setRows(rows.map((r, at) => (at === i ? { ...r, ...row } : r)));
  const keyMoves = provider.key_saved === true && fields.base_url.trim() !== (provider.base_url ?? "").trim();
  const save = async () => {
    const providerId = id || fields.provider_id.trim();
    if (!providerId) {
      host.shell.notice(t("settings.providerIdRequired"));
      return;
    }
    const tiers = Object.fromEntries(TIERS.map((tier) => [tier, fields[tier].trim()]));
    const anyTier = TIERS.some((tier) => tiers[tier]);
    if (anyTier && !tiers.strong) {
      host.shell.notice(t("settings.tierStrongRequired"));
      return;
    }
    const limits = Object.fromEntries(PERIODS.map((period) => [period, fields[period].trim()]));
    if (PERIODS.some((period) => limits[period] && whole(limits[period]!) === undefined)) {
      host.shell.notice(t("settings.quotaWhole"));
      return;
    }
    const anyLimit = PERIODS.some((period) => limits[period]);
    // A model written as an object keeps what the page does not edit of it.
    const models = modelEntries(rows);
    const config: Record<string, unknown> = {
      vendor: fields.vendor,
      api: fields.api,
      base_url: fields.base_url.trim(),
      models: models.length ? models : null,
      api_key_env: fields.api_key_env.trim(),
      tiers: anyTier ? tiers : null,
      quota: anyLimit ? Object.fromEntries(PERIODS.map((period) => [period, limits[period] ? whole(limits[period]!) : null])) : null,
    };
    // Left out, the saved key stays; null gives it up.
    if (fields.api_key) config.api_key = fields.api_key;
    else if (forgetKey) config.api_key = null;
    // The page said the saved key goes to the new address; saving is the user's yes.
    const keepKey = keyMoves && !fields.api_key && !forgetKey;
    setSaving(true);
    try {
      await host.call("settings.setProvider", {
        provider_id: providerId,
        config,
        ...(keepKey ? { keep_key: true } : {}),
        ...(fields.make_default ? { default_provider: providerId } : {}),
      });
      onDone();
    } catch (e) {
      host.shell.notice(writeFailed(e), "error");
      setSaving(false);
    }
  };
  const keyKept = provider.key_saved === true && !forgetKey;
  return (
    <form
      className="provider-form"
      data-testid="provider-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div className="pf-title">{id ? t("settings.providerEdit", { id }) : t("settings.providerAdd")}</div>
      {!id ? text("provider_id", t("settings.providerId"), type.id === "anthropic" ? "anthropic" : "openai", t("settings.providerIdHint")) : null}
      <div className="field">
        <label>{t("settings.apiType")}</label>
        <div className="seg" role="radiogroup">
          {types.map((x) => (
            <button
              type="button"
              role="radio"
              key={x.id}
              data-testid={`provider-type-${x.id}`}
              aria-checked={fields.api === x.id}
              className={fields.api === x.id ? "on" : ""}
              onClick={() => set("api", x.id)}
            >
              {typeLabel(t, x)}
            </button>
          ))}
        </div>
      </div>
      <div className="field">
        <label>{t("settings.vendor")}</label>
        <Select testId="provider-vendor" options={(VENDORS.includes(fields.vendor) ? VENDORS : [...VENDORS, fields.vendor]).map((x) => [x, x] as [string, string])} value={fields.vendor} onChange={(value) => set("vendor", value)} />
        <div className="hint">{t("settings.vendorHint")}</div>
      </div>
      {text("base_url", t("settings.baseUrl"), type.url)}
      {keyMoves && !fields.api_key && !forgetKey ? (
        <div className="hint" data-testid="provider-base-url-moved">
          {t("settings.baseUrlKeyMoves")}
        </div>
      ) : null}
      <div className="field" key="api_key">
        <label>
          {t("settings.apiKey")}
          {provider.key_saved ? (
            <span className="pill" data-testid="provider-key-saved" data-state={forgetKey ? "forgotten" : "saved"}>
              {forgetKey ? t("settings.keyWillForget") : t("settings.keySaved")}
            </span>
          ) : null}
        </label>
        <input
          type="password"
          data-testid="provider-api_key"
          value={fields.api_key}
          placeholder={keyKept ? t("settings.apiKeyKeep") : "sk-…"}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => set("api_key", e.target.value)}
        />
        {provider.key_saved ? (
          <button type="button" className="btn sm ghost" data-testid="provider-key-forget" onClick={() => setForgetKey(!forgetKey)}>
            {forgetKey ? t("settings.keyKeep") : t("settings.keyForget")}
          </button>
        ) : null}
        <div className="hint">{t("settings.apiKeyHint")}</div>
      </div>
      {text("api_key_env", t("settings.apiKeyEnv"), "OPENAI_API_KEY", t("settings.apiKeyEnvHint"))}
      {served.names.length ? (
        <datalist id={listId}>
          {served.names.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>
      ) : null}
      <div className="field" data-testid="provider-models">
        <label>
          {t("settings.models")}
          {id ? (
            <button
              type="button"
              className="btn sm ghost"
              data-testid="provider-models-fetch"
              data-state={served.failed ? "failed" : "ok"}
              title={served.failed ? t("settings.modelsFetchFailed") : t("settings.modelsRefresh")}
              aria-label={t("settings.modelsRefresh")}
              onClick={() => ask(true)}
            >
              <Glyph name="refresh" className="glyph" />
            </button>
          ) : null}
        </label>
        {rows.map((row, i) => (
          <div className="kv-row" key={i} data-testid="provider-model-row">
            <input type="text" data-testid="provider-model-id" value={row.id} placeholder={t("settings.modelId")} aria-label={t("settings.modelId")} list={served.names.length ? listId : undefined} autoComplete="off" spellCheck={false} onChange={(e) => setRow(i, { id: e.target.value })} />
            <input type="number" min={1} data-testid="provider-model-max_output" value={row.max_output} placeholder={t("settings.modelMaxOutput")} aria-label={t("settings.modelMaxOutput")} onChange={(e) => setRow(i, { max_output: e.target.value })} />
            <input type="number" min={1} data-testid="provider-model-context_window" value={row.context_window} placeholder={t("settings.modelContextWindow")} aria-label={t("settings.modelContextWindow")} onChange={(e) => setRow(i, { context_window: e.target.value })} />
            <button type="button" className="btn sm ghost" aria-label={t("common.remove")} onClick={() => setRows(rows.filter((_, at) => at !== i))}>
              <Glyph name="close" className="glyph" />
            </button>
          </div>
        ))}
        <button type="button" className="btn sm ghost" data-testid="provider-model-add" onClick={() => setRows([...rows, { id: "", max_output: "", context_window: "", rest: {} }])}>
          <Glyph name="plus" className="glyph" />
          {t("settings.modelAdd")}
        </button>
        <div className="hint">{served.failed ? `${t("settings.modelsTableHint")} · ${t("settings.modelsFetchFailed")}` : t("settings.modelsTableHint")}</div>
      </div>
      <div className="field" data-testid="provider-tiers">
        <label>{t("settings.tiers")}</label>
        {TIERS.map((tier) => text(tier, t(`settings.providerTier.${tier}`), tier === "strong" ? type.model : t("settings.tierFallback")))}
        <div className="hint">{t("settings.tiersHint")}</div>
      </div>
      <div className="field" data-testid="provider-quota">
        <label>{t("settings.quota")}</label>
        <div className="kv-row">
          {PERIODS.map((period) => (
            <input
              key={period}
              type="number"
              min={0}
              data-testid={`provider-quota-${period}`}
              value={fields[period]}
              placeholder={t(`settings.quota.${period}`)}
              aria-label={t(`settings.quota.${period}`)}
              onChange={(e) => set(period, e.target.value)}
            />
          ))}
        </div>
        <div className="hint">{t("settings.quotaHint")}</div>
      </div>
      <label className="check">
        <input type="checkbox" data-testid="provider-make-default" checked={fields.make_default} onChange={(e) => set("make_default", e.target.checked)} />
        {t("settings.providerAsDefault")}
      </label>
      <div className="pf-actions">
        <button type="button" className="btn sm outline" onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button type="submit" className="btn sm primary" data-testid="provider-save" disabled={saving}>
          {t("common.save")}
        </button>
      </div>
    </form>
  );
}

type TierKey = (typeof TIERS)[number];
const isTier = (key: string): key is TierKey => (TIERS as readonly string[]).includes(key);

/** The MCP servers of the open (project, scene). */
function McpSection({ host }: { host: HostApi }) {
  const hello = useHello();
  return <Mcp host={host} request={where(host, hello)} />;
}
