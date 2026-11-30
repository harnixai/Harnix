/** The @harnix/settings package is the `settings` extension's interface: its settings sections, by id. */

import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry, en, resetSetupSteps, setLocale, type HostApi } from "@harnix/react";

import { MODEL_STEP, ModelStep, apiOf, engineStore, extension, modelEntries, modelIds, modelRows, register } from "../src/index.tsx";

afterEach(cleanup);

describe("@harnix/settings", () => {
  it("registers its settings sections, owned by the extension", async () => {
    const calls: string[] = [];
    const host = {
      call: async (method: string) => {
        calls.push(method);
        return {};
      },
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    expect(extension).toBe("settings");
    const sections = r.at("settings.section");
    expect(sections.map((s) => s.id)).toEqual(["engine", "scenes", "models", "task-models", "mcp", "extensions", "permissions", "sandbox", "network", "privacy", "advanced"]);
    expect(sections.every((s) => s.owner === "settings" && typeof s.label() === "string")).toBe(true);
    // Each draws, and reads what it shows through the host.
    // Not connected: what reads hello waits, the rest draws.
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    for (const section of sections) render(<HarnixUiProvider client={client} strings={en}>{section.render()}</HarnixUiProvider>);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(calls.length).toBeGreaterThan(0);
  });

  it("shows each MCP server with the tool count and transport the extension reports", async () => {
    const calls: string[] = [];
    const host = {
      call: async (method: string) => {
        calls.push(method);
        return {
          servers: [{ name: "files", tier: "global", enabled: true, transport: "stdio", command: "fs", args: [], env: {}, headers: {}, unsupported: [], status: { state: "connected", tool_count: 3, auth: { state: "none", scopes: [] } } }],
          paths: { global: "/g/settings.json", scene: null, project: null },
          status_read: true,
        };
      },
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const mcp = r.at("settings.section").find((s) => s.id === "mcp")!;
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    const { findByText } = render(<HarnixUiProvider client={client} strings={en}>{mcp.render()}</HarnixUiProvider>);
    expect(await findByText("3 tools")).toBeTruthy();
    expect(await findByText("connected")).toBeTruthy();
    expect(calls).toContain("settings.mcp.list");
  });

  it("says when the project tier wrote a setting the engine does not use", async () => {
    const field = { key: "permissions.mode", type: "select", kind: "choice", section: "permissions", options: ["default", "plan"], effective: "default", source: "project", withheld: true, tiers: { global: "default", scene: null, project: "bypassPermissions" } };
    const host = {
      call: async () => ({ paths: { global: "/g", project: "/p" }, fields: [field] }),
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const permissions = r.at("settings.section").find((s) => s.id === "permissions")!;
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    const { findByText } = render(<HarnixUiProvider client={client} strings={en}>{permissions.render()}</HarnixUiProvider>);
    expect(await findByText(/not in force: an untrusted project can only tighten settings/)).toBeTruthy();
  });

  it("draws a section's engine fields from their declarations and writes one into the chosen tier, at the revision read", async () => {
    const fields = [
      { key: "permissions.mode", type: "select", section: "permissions", options: ["default", "plan"], default: "default", writable: ["global", "scene", "project"], effective: "default", source: null, withheld: false, tiers: { global: null, scene: null, project: null } },
      { key: "memory.enabled", type: "toggle", section: "engine", default: true, writable: ["global", "scene", "project"], effective: true, source: null, withheld: false, tiers: { global: null, scene: null, project: null } },
      { key: "model.max_tokens", type: "number", section: "models", min: 1, max: 1000000, writable: ["global", "scene", "project"], effective: 8000, source: "global", withheld: false, tiers: { global: 8000, scene: null, project: null } },
    ];
    const calls: [string, Record<string, unknown>][] = [];
    const host = {
      call: async (method: string, params: Record<string, unknown>) => {
        calls.push([method, params]);
        return method === "settings.describe" ? { paths: { global: "/g/settings.json", scene: "/s/settings.json" }, fields, revision: "rev-1" } : {};
      },
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const engine = r.at("settings.section").find((s) => s.id === "engine")!;
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    render(<HarnixUiProvider client={client} strings={en}>{engine.render()}</HarnixUiProvider>);
    // The engine section's own, not the permissions section's or the models section's.
    expect(await screen.findByTestId("settings-memory.enabled")).toBeTruthy();
    expect(screen.queryByTestId("settings-permissions.mode")).toBeNull();
    expect(screen.queryByTestId("settings-model.max_tokens")).toBeNull();
    // The scene tier, then a write there.
    fireEvent.change(screen.getByTestId("settings-tier"), { target: { value: "scene" } });
    fireEvent.click(screen.getByTestId("settings-memory.enabled"));
    await waitFor(() => expect(calls.some(([m]) => m === "settings.write")).toBe(true));
    const [, params] = calls.find(([m]) => m === "settings.write")!;
    expect(params).toMatchObject({ tier: "scene", changes: { "memory.enabled": false }, revision: "rev-1" });
  });

  it("sends a reader from the network section to the web's tasks, which are set with the other tasks", async () => {
    const fields = [
      { key: "web.allowed_domains", type: "list", section: "network", writable: ["global", "scene", "project"], effective: null, source: null, withheld: false, tiers: { global: null, scene: null, project: null } },
      { key: "model.tasks.web_search", type: "select", section: "task-models", options: ["strong", "balanced", "fast"], writable: ["global", "scene", "project"], effective: null, source: null, withheld: false, tiers: { global: null, scene: null, project: null } },
    ];
    const opened: (string | undefined)[] = [];
    const host = {
      call: async () => ({ paths: { global: "/g/settings.json" }, fields }),
      session: { current: () => null, context: () => null },
      settings: { open: (section?: string) => opened.push(section) },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const network = r.at("settings.section").find((s) => s.id === "network")!;
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    render(<HarnixUiProvider client={client} strings={en}>{network.render()}</HarnixUiProvider>);
    expect(await screen.findByTestId("settings-web.allowed_domains")).toBeTruthy();
    expect(screen.queryByTestId("settings-model.tasks.web_search")).toBeNull();
    fireEvent.click(screen.getByTestId("settings-web-routes"));
    expect(opened).toEqual(["task-models"]);
  });

  it("the engine's store reads describe and writes write", async () => {
    const calls: [string, unknown][] = [];
    const host = { call: async (method: string, params: unknown) => (calls.push([method, params]), { fields: [] }) } as unknown as HostApi;
    const store = engineStore(host, { scene: "code", project_root: "/p" }, "project");
    await store.load();
    await store.save({ "memory.enabled": null });
    expect(calls).toEqual([
      ["settings.describe", { scene: "code", project_root: "/p" }],
      ["settings.write", { scene: "code", project_root: "/p", tier: "project", changes: { "memory.enabled": null } }],
    ]);
  });

  const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
  const hostOf = (call: (method: string, params: Record<string, unknown>) => unknown) =>
    ({
      call: async (method: string, params: Record<string, unknown>) => call(method, params),
      session: { current: () => null, context: () => null },
      shell: { notice: () => undefined },
      dialogs: { confirm: async () => false },
    }) as unknown as HostApi;

  it("writes the engine's language, in the global tier, when the language is chosen", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const host = hostOf((method, params) => (calls.push([method, params]), {}));
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    setLocale("en");
    setLocale("auto");
    expect(calls.filter(([m]) => m === "settings.write")).toEqual([
      ["settings.write", { tier: "global", changes: { "prompt.language": "en" } }],
      ["settings.write", { tier: "global", changes: { "prompt.language": null } }],
    ]);
    // Registered again, it still writes once a choice.
    r.activate(extension, () => register(r, host));
    calls.length = 0;
    setLocale("zh-CN");
    expect(calls).toHaveLength(1);
    setLocale("auto");
  });

  const flag = { key: "telemetry.enabled", type: "toggle", section: "privacy", default: false, writable: ["global"], hint: "settings.hint.telemetry.enabled", effective: true, source: "global", withheld: false, tiers: { global: true, scene: null, project: null } };

  it("says what telemetry records and writes the switch into the global tier whichever tier was last chosen", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const host = hostOf((method, params) => (calls.push([method, params]), method === "settings.describe" ? { paths: { global: "/g/settings.json", scene: "/s/settings.json" }, fields: [flag], revision: "r1" } : {}));
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const privacy = r.at("settings.section").find((s) => s.id === "privacy")!;
    render(<HarnixUiProvider client={client} strings={en}>{privacy.render()}</HarnixUiProvider>);
    expect(screen.getByTestId("privacy-explain").textContent).toMatch(/no prompts, no message text/);
    expect(await screen.findByTestId("settings-telemetry.enabled")).toBeTruthy();
    expect(screen.queryByTestId("settings-tier")).toBeNull();
    expect(screen.getByTestId("settings-file-global").textContent).toBe("/g/settings.json");
    expect(screen.queryByTestId("settings-file-scene")).toBeNull();
    fireEvent.click(screen.getByTestId("settings-telemetry.enabled"));
    await waitFor(() => expect(calls.some(([m]) => m === "settings.write")).toBe(true));
    expect(calls.find(([m]) => m === "settings.write")![1]).toMatchObject({ tier: "global", changes: { "telemetry.enabled": false }, revision: "r1" });
  });

  it("shows the advanced values with the tier that set them and the file to edit, and offers no control", async () => {
    const advanced = (key: string, effective: unknown, source: string | null) => ({ key, type: "json", section: "advanced", writable: [], effective, source, tiers: { global: source === "global" ? effective : null, scene: null, project: null } });
    const fields = [advanced("turn", { max_model_calls: 25 }, "global"), advanced("hooks", { PreToolUse: 2 }, "project"), advanced("team", null, null), flag];
    const host = hostOf((method) => (method === "settings.describe" ? { paths: { global: "/g/settings.json", project: "/p/.harnix/settings.json" }, fields, revision: "r1" } : {}));
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const section = r.at("settings.section").find((s) => s.id === "advanced")!;
    render(<HarnixUiProvider client={client} strings={en}>{section.render()}</HarnixUiProvider>);
    expect((await screen.findByTestId("settings-turn")).textContent).toBe('{"max_model_calls":25}');
    expect(screen.getByTestId("settings-turn").dataset.source).toBe("global");
    expect(screen.getByTestId("settings-hooks").textContent).toBe('{"PreToolUse":2}');
    expect(screen.getByTestId("settings-hooks").dataset.source).toBe("project");
    expect(screen.getByTestId("settings-team").textContent).toBe("not set");
    // Only the advanced fields; no input to change one; a path for each tier that has a file.
    expect(screen.queryByTestId("settings-telemetry.enabled")).toBeNull();
    expect(document.querySelector("[data-testid=advanced] input, [data-testid=advanced] select")).toBeNull();
    expect(screen.getByTestId("settings-file-global").textContent).toBe("/g/settings.json");
    expect(screen.getByTestId("settings-file-project").textContent).toBe("/p/.harnix/settings.json");
    expect(screen.getByTestId("settings-file-copy-project")).toBeTruthy();
  });

  it("a provider's protocol is kept as it is: a known one, a new one, and one the table lacks", () => {
    expect(apiOf({ api: "openai_responses" }).id).toBe("openai_responses");
    expect(apiOf({ api: "openai_chat" }).id).toBe("openai_chat");
    expect(apiOf({ api: "anthropic" }).id).toBe("anthropic");
    expect(apiOf({}).id).toBe("anthropic");
    expect(apiOf({ api: "mystery" })).toMatchObject({ id: "mystery", label: "" });
  });

  /** The models section, over providers given here (in the engine's order); `calls` is what it asked. */
  function models(providers: Record<string, unknown>[], calls: [string, Record<string, unknown>][] = [], served: unknown = { models: [] }, notices: string[] = []) {
    const host = {
      call: async (method: string, params: Record<string, unknown>) => {
        calls.push([method, params]);
        if (method === "settings.listModels") {
          if (served instanceof Error) throw served;
          return served;
        }
        return method === "settings.describe" ? { paths: { global: "/g/settings.json" }, fields: [], providers: { providers, order: providers.map((p) => p.id) } } : {};
      },
      session: { current: () => null, context: () => null },
      shell: { notice: (message: string) => void notices.push(message) },
      dialogs: { confirm: async () => false },
    } as unknown as HostApi;
    const r = new Registry();
    r.activate(extension, () => register(r, host));
    const section = r.at("settings.section").find((s) => s.id === "models")!;
    const client = { status: "closed", detail: undefined, onStatus: () => () => undefined, call: async () => ({}) } as unknown as HarnixClient;
    return render(<HarnixUiProvider client={client} strings={en}>{section.render()}</HarnixUiProvider>);
  }

  it("a provider's key is shown as saved, or as the environment variable it is read from, never as a value", async () => {
    const { container } = models([
      { id: "stored", api: "anthropic", key_saved: true },
      { id: "env", api: "openai_chat", api_key_env: "DEEPSEEK_API_KEY", base_url: "https://api.deepseek.com" },
      { id: "none", api: "anthropic" },
    ]);
    await screen.findByTestId("providers");
    const key = (id: string) => container.querySelector(`[data-provider="${id}"] [data-testid="provider-key"]`)!;
    expect(key("stored").getAttribute("data-state")).toBe("stored");
    expect(key("stored").textContent).toBe("key saved");
    expect(key("env").getAttribute("data-state")).toBe("env");
    expect(key("env").textContent).toBe("key from $DEEPSEEK_API_KEY");
    expect(key("none").getAttribute("data-state")).toBe("missing");
  });

  it("a provider's key is detected or missing as the engine says, with where it comes from", async () => {
    const { container } = models([
      { id: "stored", api: "anthropic", key_saved: true, credential_present: true },
      { id: "env", api: "openai_chat", api_key_env: "DEEPSEEK_API_KEY", base_url: "https://api.deepseek.com", credential_present: false },
    ]);
    await screen.findByTestId("providers");
    const key = (id: string) => container.querySelector(`[data-provider="${id}"] [data-testid="provider-key"]`)!;
    expect([key("stored").getAttribute("data-state"), key("stored").getAttribute("data-source"), key("stored").textContent]).toEqual(["present", "stored", "key detected"]);
    expect(key("stored").getAttribute("title")).toBe("A key is saved for it");
    expect([key("env").getAttribute("data-state"), key("env").textContent]).toEqual(["missing", "key missing"]);
    expect(key("env").getAttribute("title")).toContain("DEEPSEEK_API_KEY");
  });

  it("the first of the order is the default provider, and another is made the default by name", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const { container } = models([{ id: "a", api: "anthropic" }, { id: "b", api: "openai_chat", base_url: "https://x" }], calls);
    await screen.findByTestId("providers");
    expect(container.querySelector('[data-provider="a"]')!.getAttribute("data-state")).toBe("default");
    expect(container.querySelector('[data-provider="b"]')!.getAttribute("data-state")).toBeNull();
    fireEvent.click(container.querySelector('[data-provider="b"] [data-testid="provider-default"]')!);
    await waitFor(() => expect(calls.some(([m]) => m === "settings.setProvider")).toBe(true));
    expect(calls.find(([m]) => m === "settings.setProvider")![1]).toEqual({ provider_id: "b", default_provider: "b" });
  });

  it("an engine's own provider can be edited into a definition but not deleted", async () => {
    const { container } = models([{ id: "anthropic", api: "anthropic", builtin: true }]);
    await screen.findByTestId("providers");
    expect(container.querySelector('[data-provider="anthropic"] [data-testid="provider-edit"]')).toBeTruthy();
    expect(container.querySelector('[data-provider="anthropic"] [data-testid="provider-delete"]')).toBeNull();
  });

  it("a provider's vendor, tiers, quota and key variable are written with it, and a saved key is left alone", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const { container } = models([{ id: "ds", vendor: "deepseek", api: "openai_chat", base_url: "https://api.deepseek.com", key_saved: true, models: ["deepseek-chat"], tiers: { strong: "deepseek-chat" } }], calls);
    await screen.findByTestId("providers");
    fireEvent.click(container.querySelector('[data-provider="ds"] [data-testid="provider-edit"]')!);
    const form = await screen.findByTestId("provider-form");
    // The saved key is not shown, only that there is one.
    const key = form.querySelector('[data-testid="provider-api_key"]') as HTMLInputElement;
    expect([key.value, key.placeholder]).toEqual(["", "A key is saved: type to replace it"]);
    expect(form.querySelector('[data-testid="provider-key-saved"]')!.textContent).toBe("key saved");
    expect((form.querySelector('[data-testid="provider-vendor"]') as HTMLSelectElement).value).toBe("deepseek");
    expect((form.querySelector('[data-testid="provider-strong"]') as HTMLInputElement).value).toBe("deepseek-chat");
    fireEvent.change(form.querySelector('[data-testid="provider-vendor"]')!, { target: { value: "generic" } });
    fireEvent.change(form.querySelector('[data-testid="provider-fast"]')!, { target: { value: "deepseek-lite" } });
    fireEvent.change(form.querySelector('[data-testid="provider-quota-day"]')!, { target: { value: "5000000" } });
    fireEvent.change(form.querySelector('[data-testid="provider-api_key_env"]')!, { target: { value: "DEEPSEEK_API_KEY" } });
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(calls.some(([m]) => m === "settings.setProvider")).toBe(true));
    const [, params] = calls.find(([m]) => m === "settings.setProvider")!;
    expect(params).toMatchObject({
      provider_id: "ds",
      config: {
        vendor: "generic",
        api: "openai_chat",
        api_key_env: "DEEPSEEK_API_KEY",
        tiers: { strong: "deepseek-chat", balanced: "", fast: "deepseek-lite" },
        quota: { day: 5000000, week: null, month: null },
      },
    });
    expect("api_key" in (params.config as Record<string, unknown>)).toBe(false);
    // The 0.3 settings of a provider are gone.
    for (const gone of ["api_type", "default_model", "thinking_toggle", "reasoning_passback"]) expect(gone in (params.config as Record<string, unknown>)).toBe(false);
  });

  it("moving a provider with a saved key to another address says so and keeps the key on purpose", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const { container } = models([{ id: "a", api: "openai_chat", base_url: "https://a.example/v1", key_saved: true }], calls);
    await screen.findByTestId("providers");
    fireEvent.click(container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
    const form = await screen.findByTestId("provider-form");
    expect(form.querySelector('[data-testid="provider-base-url-moved"]')).toBeNull();
    fireEvent.change(form.querySelector('[data-testid="provider-base_url"]')!, { target: { value: "https://b.example/v1" } });
    expect(form.querySelector('[data-testid="provider-base-url-moved"]')).not.toBeNull();
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(calls.some(([m]) => m === "settings.setProvider")).toBe(true));
    expect(calls.find(([m]) => m === "settings.setProvider")![1].keep_key).toBe(true);
  });

  it("a key typed is sent, and the saved one is given up only when asked", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const { container } = models([{ id: "a", api: "anthropic", key_saved: true }], calls);
    await screen.findByTestId("providers");
    const open = async () => {
      fireEvent.click(container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
      return screen.findByTestId("provider-form");
    };
    let form = await open();
    fireEvent.change(form.querySelector('[data-testid="provider-api_key"]')!, { target: { value: "sk-new" } });
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(calls.filter(([m]) => m === "settings.setProvider").length).toBe(1));
    expect((calls.find(([m]) => m === "settings.setProvider")![1].config as Record<string, unknown>).api_key).toBe("sk-new");
    // Forgetting it sends null.
    cleanup();
    calls.length = 0;
    const again = models([{ id: "a", api: "anthropic", key_saved: true }], calls);
    await screen.findByTestId("providers");
    fireEvent.click(again.container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
    form = await screen.findByTestId("provider-form");
    fireEvent.click(form.querySelector('[data-testid="provider-key-forget"]')!);
    expect(form.querySelector('[data-testid="provider-key-saved"]')!.getAttribute("data-state")).toBe("forgotten");
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(calls.some(([m]) => m === "settings.setProvider")).toBe(true));
    expect((calls.find(([m]) => m === "settings.setProvider")![1].config as Record<string, unknown>).api_key).toBeNull();
  });

  it("a tier given without the strong model, or a quota that is not a whole number, is not sent", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const notices: string[] = [];
    const { container } = models([{ id: "a", api: "anthropic" }], calls, { models: [] }, notices);
    await screen.findByTestId("providers");
    fireEvent.click(container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
    const form = await screen.findByTestId("provider-form");
    fireEvent.change(form.querySelector('[data-testid="provider-fast"]')!, { target: { value: "small" } });
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(notices).toEqual(["Name the strong model first: it is required once a tier is given"]));
    fireEvent.change(form.querySelector('[data-testid="provider-fast"]')!, { target: { value: "" } });
    fireEvent.change(form.querySelector('[data-testid="provider-quota-day"]')!, { target: { value: "1.5" } });
    // The browser's own check of the number input would stop a click: submit the form itself.
    fireEvent.submit(form);
    await waitFor(() => expect(notices[1]).toBe("A token limit is a whole number"));
    expect(calls.some(([m]) => m === "settings.setProvider")).toBe(false);
  });

  it("a provider's models are rows with what the engine is told of each, and an object keeps what the page does not edit", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const big = { id: "m-big", max_output: 8192, reasoning_levels: ["low", "high"] };
    const { container } = models([{ id: "a", api: "anthropic", key_saved: true, tiers: { strong: "m" }, models: ["m", big] }], calls, { models: [{ id: "m" }, { id: "m-served", display_name: "M" }] });
    await screen.findByTestId("providers");
    expect(container.querySelector('[data-provider="a"] .pc-meta')!.textContent).toContain("m · m-big");
    fireEvent.click(container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
    const form = await screen.findByTestId("provider-form");
    const ids = () => [...form.querySelectorAll<HTMLInputElement>('[data-testid="provider-model-id"]')].map((i) => i.value);
    expect(ids()).toEqual(["m", "m-big"]);
    expect([...form.querySelectorAll<HTMLInputElement>('[data-testid="provider-model-max_output"]')].map((i) => i.value)).toEqual(["", "8192"]);
    // The endpoint is asked which models it serves, for the provider being edited.
    await waitFor(() => expect(calls.find(([m]) => m === "settings.listModels")?.[1]).toMatchObject({ provider: "a" }));
    await waitFor(() => expect(form.querySelector("datalist")?.querySelectorAll("option").length).toBe(2));
    // The first one given a context window, the second taken out, a new one added.
    fireEvent.change(form.querySelectorAll('[data-testid="provider-model-context_window"]')[0]!, { target: { value: "128000" } });
    fireEvent.change(form.querySelectorAll('[data-testid="provider-model-max_output"]')[1]!, { target: { value: "4096" } });
    fireEvent.click(form.querySelector('[data-testid="provider-model-add"]')!);
    fireEvent.change(form.querySelectorAll('[data-testid="provider-model-id"]')[2]!, { target: { value: "m-served" } });
    fireEvent.click(form.querySelector('[data-testid="provider-save"]')!);
    await waitFor(() => expect(calls.some(([m]) => m === "settings.setProvider")).toBe(true));
    const config = calls.find(([m]) => m === "settings.setProvider")![1].config as Record<string, unknown>;
    expect(config.models).toEqual([{ id: "m", context_window: 128000 }, { id: "m-big", max_output: 4096, reasoning_levels: ["low", "high"] }, "m-served"]);
  });

  it("a provider's models are typed in when the endpoint cannot be asked", async () => {
    const calls: [string, Record<string, unknown>][] = [];
    const { container } = models([{ id: "a", api: "anthropic", key_saved: true }], calls, Object.assign(new Error("the endpoint does not list models"), { code: -32027 }));
    await screen.findByTestId("providers");
    fireEvent.click(container.querySelector('[data-provider="a"] [data-testid="provider-edit"]')!);
    const form = await screen.findByTestId("provider-form");
    await waitFor(() => expect(form.querySelector('[data-testid="provider-models-fetch"]')!.getAttribute("data-state")).toBe("failed"));
    expect(form.querySelector("datalist")).toBeNull();
    fireEvent.click(form.querySelector('[data-testid="provider-models-fetch"]')!);
    await waitFor(() => expect(calls.filter(([m]) => m === "settings.listModels").length).toBe(2));
  });

  it("the rows a provider's models are edited as round-trip", () => {
    const rows = modelRows(["a", { id: "b", context_window: 1000, input_types: ["text"] }]);
    expect(rows.map((r) => [r.id, r.context_window])).toEqual([["a", ""], ["b", "1000"]]);
    expect(modelEntries(rows)).toEqual(["a", { id: "b", context_window: 1000, input_types: ["text"] }]);
    // Blank, repeated and not a whole number: left out.
    expect(modelEntries([...rows, { id: " ", max_output: "", context_window: "", rest: {} }, { id: "a", max_output: "x", context_window: "", rest: {} }])).toEqual(["a", { id: "b", context_window: 1000, input_types: ["text"] }]);
    expect(modelEntries([{ id: "c", max_output: "1.5", context_window: "-3", rest: {} }])).toEqual(["c"]);
    expect(modelIds({ models: [{ id: "x" }, { id: "x" }, { id: "" }, "y", 3] })).toEqual(["x", "y"]);
  });
});

describe("the first-run model step", () => {
  afterEach(() => {
    localStorage.clear();
    resetSetupSteps();
  });

  /** A host whose hello says what `engine` is now, and whose dialogs can be closed. */
  function stepHost(engine: Record<string, unknown>) {
    const modal = new Set<(open: boolean) => void>();
    const opened: (string | undefined)[] = [];
    const host = {
      engine,
      opened,
      closeModal: () => modal.forEach((fn) => fn(false)),
      call: async (method: string) => (method === "harnix.hello" ? { engine: host.engine } : {}),
      modal: { onChange: (fn: (open: boolean) => void) => (modal.add(fn), () => modal.delete(fn)) },
      settings: { open: (section?: string) => void opened.push(section) },
    };
    return host as unknown as HostApi & { engine: Record<string, unknown>; opened: (string | undefined)[]; closeModal(): void };
  }

  const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

  it("is a home card of the extension's, first", () => {
    const r = new Registry();
    r.activate(extension, () => register(r, stepHost({})));
    expect(r.at("home.card").map((c) => [c.id, c.order, c.owner, c.title])).toEqual([[MODEL_STEP, 10, "settings", undefined]]);
  });

  it("asks for a model while none is configured, and says it is done once one is", async () => {
    const host = stepHost({ has_credentials: false, providers: { providers: {}, default_provider: null } });
    const page = render(<ModelStep host={host} />);
    await settle();
    const step = () => page.container.querySelector(`[data-step="${MODEL_STEP}"]`) as HTMLElement | null;
    expect(step()?.dataset.state).toBe("todo");
    fireEvent.click(page.getByTestId("setup-model-open"));
    expect(host.opened).toEqual(["models"]);

    // A provider is added in the settings; hello is read again when the panel closes.
    host.engine = { has_credentials: true, providers: { providers: { anthropic: { default_model: "claude-x" } }, default_provider: "anthropic" } };
    host.closeModal();
    await settle();
    expect(step()?.dataset.state).toBe("done");
    expect(step()!.textContent).toContain("claude-x");
  });

  it("draws nothing when a model was there from the start", async () => {
    const host = stepHost({ has_credentials: true, providers: { providers: {}, default_provider: null } });
    const page = render(<ModelStep host={host} />);
    await settle();
    expect(page.container.innerHTML).toBe("");
  });
});
