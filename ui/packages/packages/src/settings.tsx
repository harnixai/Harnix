/**
 * Settings → the extension packages installed here, and the store's catalog.
 *
 * Installed: each with its version, how far it is trusted (countersigned by the store, signed by a
 * publisher the profile trusts, or unsigned), whether it runs; its permissions — every capability
 * as a sentence, and what the shell draws for it from its manifest; what it keeps, with a button
 * that clears it; and its switches — enable or disable, update when the store has a newer version,
 * uninstall.
 *
 * The store: what it offers this Harnix, each with an install button. Installing and updating go
 * through the disclosure, the shell's dialog over the settings: the backend answers what the
 * package would be granted (for an update, only what it adds) and a digest, the dialog shows it,
 * and only "Install" / "Update" in it sends the digest back. Nothing is installed by a click
 * anywhere else. An update that asks for nothing more is done without asking. Clearing and
 * uninstalling are confirmed in the shell's dialog too.
 *
 * From a file (`FileInstaller`, the Extensions section's installer of `.hxp`): the file is sent up
 * the bulk channel, and `packages.installFile {path, ask}` discloses it the same way, in the same
 * dialog; only its "Install" sends the digest back.
 */

import { useEffect, useRef, useState } from "react";
import { type CapabilityLine, type Inline, type PackageRow, type PackagesList } from "@harnix/core";
import { DialogBody, DialogFoot, SettingsRow, SettingsSection, SettingsValue, fileSize, t, useHello, useSettingsReload, useT, type HostApi, explainError } from "@harnix/react";

import { SandboxAlert } from "./sandbox.tsx";

/** A disclosure's line: the list's, and in an update's `added`, since which version. */
type Line = CapabilityLine & { from?: number };

interface CatalogPackage {
  id: string;
  title?: string | null;
  publisher: string;
  description?: string | null;
  latest?: string | null;
  installable?: boolean;
  installed?: string;
}

interface Asked {
  id: string;
  version: string;
  consent?: "required";
  digest?: string;
  up_to_date?: boolean;
  disclosure?: {
    title?: string | null;
    publisher?: string;
    description?: string | null;
    trust?: string;
    lines?: Line[];
    ui_in_page?: boolean;
    inline?: Inline | null;
    update?: { from: string; added: Line[]; downgrade?: boolean };
    /** Its signature is true and nobody trusts the publisher: the person may, from this dialog. */
    trust_offer?: { publisher: string; key: string };
  };
}

/** What `packages.trustedPublishers` answers: the publishers the person trusted from the installer. */
interface TrustedPublishers {
  publishers?: { publisher: string; key: string; at_ms: number; packages: string[] }[];
}

/** What a person is asked to agree to, and how to go ahead. */
interface Pending {
  method: "packages.install" | "packages.update" | "packages.installFile";
  asked: Asked;
  version?: string;
  /** From a file: where it was uploaded to, on the host. */
  path?: string;
  /** Back to an older version, which the person chose by name: asked and consented to as such. */
  downgrade?: boolean;
}

/** `a` is an older version than `b`: compared part by part as numbers, a pre-release ignored. */
export function older(a: string, b: string): boolean {
  const parts = (v: string) => v.split("-")[0]!.split(".").map((n) => Number(n) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i += 1) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) < (y[i] ?? 0);
  }
  return false;
}

/** What a line lets it do, in a sentence: the words, the value, and why it matters. */
function LineText({ line }: { line: Line }) {
  const t = useT();
  const raw = String(line.value);
  let key = `packages.cap.${line.capability}`;
  let value = raw;
  if (line.capability === "storage_mb") value = t("packages.megabytes", { size: raw });
  // A line that is the whole of what it says: nothing to show beside it.
  if (line.value === true || line.capability === "events" || line.capability === "prompt") value = "";
  if (line.capability === "calls" && raw.startsWith("topic:")) {
    key = "packages.cap.callsTopic";
    value = raw.slice("topic:".length);
  }
  if (line.capability === "fs") key = raw.startsWith("${data}") ? "packages.cap.fsData" : "packages.cap.fsProject";
  if (line.capability === "inline") {
    const [what, ...rest] = raw.split(" ");
    key = what === "command" ? "packages.cap.inlineCommand" : "packages.cap.inlineGroup";
    value = rest.join(" ");
  }
  const from = line.from !== undefined ? ` (${t("packages.from", { value: t("packages.megabytes", { size: String(line.from) }) })})` : "";
  const why = ["net", "net_local", "env", "calls", "ui", "ui_calls", "events", "prompt", "route", "frames", "agent", "agent_mcp", "agent_hook", "agent_ui"].includes(line.capability) ? t(`packages.cap.why.${line.capability}`) : "";
  return (
    <li data-capability={line.capability}>
      <span className="packages-cap">{t(key)}</span>
      {value ? <> <code>{value}</code></> : null}
      {from}
      {why ? <span className="packages-why"> — {why}</span> : null}
    </li>
  );
}

function Lines({ lines, empty }: { lines: Line[]; empty: string }) {
  if (!lines.length) return <div className="hint">{empty}</div>;
  return (
    <ul className="packages-lines">
      {lines.map((line, i) => (
        <LineText key={i} line={line} />
      ))}
    </ul>
  );
}

/** What the shell draws for it from its manifest, a line each. */
function InlinePoints({ inline }: { inline: Inline | null | undefined }) {
  const t = useT();
  const items: [string, string][] = [
    ...(inline?.tool_row ?? []).map((r): [string, string] => ["tool_row", r.tool]),
    ...(inline?.flow_block ?? []).map((b): [string, string] => ["flow_block", b.kind]),
    ...(inline?.command ?? []).map((c): [string, string] => ["command", `${c.trigger}${c.name}`]),
    ...(inline?.sidebar_group ?? []).map((g): [string, string] => ["sidebar_group", g.space ?? ""]),
  ];
  if (!items.length) return null;
  return (
    <>
      <div className="hint">{t("packages.inlinePoints")}</div>
      <ul className="packages-lines">
        {items.map(([point, name], i) => (
          <li key={i} data-inline={point}>
            <span className="packages-cap">{t(`packages.inline.${point}`)}</span> <code>{name}</code>
          </li>
        ))}
      </ul>
    </>
  );
}

interface NativeAccess {
  allowUnrestricted: boolean;
  grants: { grant: string; program: string; project: string; unrestricted: boolean }[];
}

function ProjectAccess({ host, id, line }: { host: HostApi; id: string; line: Line }) {
  const t = useT();
  const [program, , , , sha256] = String(line.value).split(" ");
  const [project, setProject] = useState("");
  const [access, setAccess] = useState<NativeAccess>();
  const [full, setFull] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    void host.call<NativeAccess>("packages.sidecarGrant", { id, action: "list" })
      .then((a) => { if (active) setAccess(a); }, (e) => { if (active) setError(explainError(e)); });
    return () => { active = false; };
  }, [host, id]);
  async function change(grant?: string) {
    setBusy(true);
    setError("");
    try {
      await host.call("packages.sidecarGrant", grant ? { id, action: "revoke", grant }
        : { id, action: "authorize", project, program, sha256, unrestricted: full });
      setProject("");
      setFull(false);
      setAccess(await host.call<NativeAccess>("packages.sidecarGrant", { id, action: "list" }));
    } catch (e) {
      setError(explainError(e));
    } finally {
      setBusy(false);
    }
  }
  return <div data-testid="native-access" data-program={program}>
    <div className="packages-sub">{program} · {t("packages.nativeScope")}</div>
    {access?.grants.filter((g) => g.program === program).map((g) => (
      <div key={g.grant}><code>{g.project}</code> {g.unrestricted && t("packages.nativeFull")}
        <button type="button" className="btn sm danger" data-testid="native-revoke" disabled={busy} onClick={() => void change(g.grant)}>{t("packages.nativeRevoke")}</button>
      </div>
    ))}
    <label>{t("packages.nativePath")} <input value={project} disabled={busy} onChange={(e) => setProject(e.target.value)} /></label>
    {access?.allowUnrestricted && <label><input type="checkbox" checked={full} disabled={busy} onChange={(e) => setFull(e.target.checked)} />{t("packages.nativeFull")}</label>}
    <button type="button" className="btn sm outline" data-testid="native-authorize" disabled={busy || !access || !project.startsWith("/")} onClick={() => void change()}>{t("packages.nativeAllow")}</button>
    {error && <div role="alert">{error}</div>}
  </div>;
}

export function PackagesSettings({ host }: { host: HostApi }) {
  const t = useT();
  const reload = useSettingsReload();
  const [busy, setBusy] = useState(false);
  const [latest, setLatest] = useState<Record<string, string>>({});

  const fail = (e: unknown) => host.shell.notice(explainError(e), "error");
  /** Ask; a disclosure waits for the person, anything else is done. */
  const ask = async (method: "packages.install" | "packages.update", id: string, version?: string, downgrade?: boolean) => {
    setBusy(true);
    let asked: Asked;
    try {
      asked = await host.call<Asked>(method, { id, version, ...(downgrade ? { allow_downgrade: true } : {}) });
    } catch (e) {
      fail(e);
      return;
    } finally {
      setBusy(false);
    }
    if (asked.consent !== "required") {
      if (asked.up_to_date) host.shell.notice(t("packages.upToDate", { name: id }));
      reload();
      return;
    }
    const pending = { method, asked, version, downgrade };
    const done = await host.dialogs.open<Asked>((close) => <Disclosure host={host} first={pending} close={close} />, { title: disclosureTitle(pending) });
    if (done) reload();
  };
  const act = (method: string, params: unknown) =>
    host
      .call(method, params)
      .then(reload)
      .catch(fail);
  /** Something that cannot be undone, confirmed first in the shell's dialog. */
  const confirmed = async (title: string, message: string, run: () => Promise<unknown>) => {
    if (!(await host.dialogs.confirm(message, { title, confirm: title, danger: true }))) return;
    setBusy(true);
    try {
      await run();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
      reload();
    }
  };

  return (
    <>
      <SettingsSection title={t("packages.installed")} load={() => host.call<Partial<PackagesList>>("packages.list", {})}>
        {(data) => {
          const rows = data.packages ?? [];
          const sandbox = <SandboxAlert sandbox={data.runtime?.sandbox} />;
          if (!rows.length) return <>{sandbox}<div className="hint">{t("packages.none")}</div></>;
          return (
            <>
              {sandbox}
              {rows.map((a) => {
                const listed = latest[a.id] && latest[a.id] !== a.version ? latest[a.id]! : null;
                // The store's newest is older than this one (it took the newer back): going there is
                // a choice of its own, named as one, and disclosed as a downgrade.
                const back = listed && older(listed, a.version) ? listed : null;
                const newer = back ? null : listed;
                const name = a.title || a.id;
                const state = a.enabled ? (a.runtime?.state ?? "stopped") : "stopped";
                const hint = [a.id, trustText(a.trust), t(`packages.state.${state}`)];
                if (state === "failed" || state === "faulted") hint.push(a.runtime?.reason ?? "");
                return (
                  <div
                    key={a.id}
                    className="packages-item"
                    data-testid="package-installed"
                    data-package={a.id}
                    data-version={a.version}
                    data-trust={a.trust ?? "unsigned"}
                    data-state={state}
                  >
                    <SettingsRow label={`${name} ${a.version}`} hint={hint.filter(Boolean).join(" · ")}>
                      <SettingsValue tone={state === "running" || state === "hibernating" ? "ok" : state === "failed" || state === "faulted" ? "err" : undefined}>
                        {a.enabled ? t("packages.enabled") : t("packages.disabled")}
                      </SettingsValue>
                      <button
                        type="button"
                        className="btn sm outline"
                        data-testid="package-toggle"
                        disabled={busy}
                        onClick={() => void act(a.enabled ? "packages.disable" : "packages.enable", { id: a.id })}
                      >
                        {a.enabled ? t("packages.disable") : t("packages.enable")}
                      </button>
                      {a.source === "store" ? (
                        back ? (
                          <button
                            type="button"
                            className="btn sm outline"
                            data-testid="package-update"
                            data-direction="back"
                            disabled={busy}
                            onClick={() => void ask("packages.update", a.id, back, true)}
                          >
                            {t("packages.downgradeTo", { version: back })}
                          </button>
                        ) : (
                          <button type="button" className="btn sm outline" data-testid="package-update" disabled={busy} onClick={() => void ask("packages.update", a.id)}>
                            {newer ? t("packages.updateTo", { version: newer }) : t("packages.update")}
                          </button>
                        )
                      ) : null}
                      <button
                        type="button"
                        className="btn sm danger"
                        data-testid="package-uninstall"
                        disabled={busy}
                        onClick={() => void confirmed(t("packages.uninstall"), t("packages.uninstallConfirm", { name }), () => host.call("packages.uninstall", { id: a.id }))}
                      >
                        {t("packages.uninstall")}
                      </button>
                    </SettingsRow>
                    <div className="packages-permissions" data-testid="package-permissions">
                      <div className="packages-sub">{t("packages.permissions")}</div>
                      <Lines lines={a.ext?.lines ?? []} empty={t("packages.asksNothing")} />
                      {a.enabled && a.ext?.lines?.filter((l) => l.capability === "native").map((line) => (
                        <ProjectAccess key={String(line.value)} id={a.id} host={host} line={line} />
                      ))}
                      <InlinePoints inline={a.ext?.inline} />
                    </div>
                    <SettingsRow label={t("packages.data", { size: fileSize(a.data_bytes ?? undefined) })}>
                      <SettingsValue>
                        <span data-testid="package-data" data-bytes={a.data_bytes ?? 0}>
                          {fileSize(a.data_bytes ?? undefined)}
                        </span>
                      </SettingsValue>
                      <button
                        type="button"
                        className="btn sm outline"
                        data-testid="package-clear"
                        disabled={busy || !a.data_bytes}
                        onClick={() =>
                          void confirmed(t("packages.clearData"), t("packages.clearDataConfirm", { name, size: fileSize(a.data_bytes ?? undefined) }), async () => {
                            const done = await host.call<{ cleared_bytes?: number }>("packages.clearData", { id: a.id });
                            host.shell.notice(t("packages.cleared", { name, size: fileSize(done.cleared_bytes) }));
                          })
                        }
                      >
                        {t("packages.clearData")}
                      </button>
                    </SettingsRow>
                  </div>
                );
              })}
            </>
          );
        }}
      </SettingsSection>
      <SettingsSection
        title={t("packages.store")}
        load={() =>
          host.call<{ name?: string | null; store?: string; packages?: CatalogPackage[]; unavailable?: boolean }>("packages.catalog", {}).then((catalog) => {
            setLatest(Object.fromEntries((catalog.packages ?? []).filter((c) => c.latest).map((c) => [c.id, c.latest as string])));
            return catalog;
          })
        }
      >
        {(catalog) =>
          catalog.unavailable ? (
            <div data-testid="package-store-coming">
              <div className="hint">{t("packages.store.coming")}</div>
              <div className="hint">{t("packages.store.comingHint")}</div>
            </div>
          ) : (
          <>
            <div className="hint">{catalog.name ? `${catalog.name} · ${catalog.store ?? ""}` : catalog.store}</div>
            {!(catalog.packages ?? []).length ? <div className="hint">{t("packages.storeEmpty")}</div> : null}
            {(catalog.packages ?? []).map((c) => (
              <div key={c.id} data-testid="package-offered" data-package={c.id}>
                <SettingsRow label={`${c.title || c.id} ${c.latest ?? ""}`} hint={[c.id, c.publisher, c.description].filter(Boolean).join(" · ")}>
                  {c.installed ? (
                    <SettingsValue tone="ok">{t("packages.installedVersion", { version: c.installed })}</SettingsValue>
                  ) : c.installable ? (
                    <button type="button" className="btn sm outline" data-testid="package-install" disabled={busy} onClick={() => void ask("packages.install", c.id)}>
                      {t("packages.install")}
                    </button>
                  ) : (
                    <SettingsValue>{t("packages.noBuild")}</SettingsValue>
                  )}
                </SettingsRow>
              </div>
            ))}
          </>
          )
        }
      </SettingsSection>
      <SettingsSection title={t("packages.trusted.title")} load={() => host.call<TrustedPublishers>("packages.trustedPublishers", {})}>
        {(data) => {
          const rows = data.publishers ?? [];
          if (!rows.length) return <div className="hint">{t("packages.trusted.none")}</div>;
          return (
            <>
              {rows.map((p) => (
                <div key={`${p.publisher}:${p.key}`} data-testid="publisher-trusted" data-publisher={p.publisher}>
                  <SettingsRow
                    label={p.publisher}
                    hint={[
                      t("packages.trust.key", { key: `${p.key.slice(0, 12)}…` }),
                      t("packages.trusted.since", { date: new Date(p.at_ms).toLocaleDateString() }),
                      p.packages.length ? t("packages.trusted.packages", { names: p.packages.join(", ") }) : "",
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  >
                    <button
                      type="button"
                      className="btn sm danger"
                      data-testid="publisher-revoke"
                      disabled={busy}
                      onClick={() =>
                        void confirmed(
                          t("packages.trusted.revoke"),
                          p.packages.length
                            ? t("packages.trusted.revokeConfirm", { publisher: p.publisher, names: p.packages.join(", ") })
                            : t("packages.trusted.revokeConfirmNone", { publisher: p.publisher }),
                          async () => {
                            await host.call("packages.untrustPublisher", { publisher: p.publisher, key: p.key });
                            host.shell.notice(t("packages.trusted.revoked", { publisher: p.publisher }));
                          },
                        )
                      }
                    >
                      {t("packages.trusted.revoke")}
                    </button>
                  </SettingsRow>
                </div>
              ))}
            </>
          );
        }}
      </SettingsSection>
    </>
  );
}

const trustText = (value: string | undefined) => t(`packages.trust.${value ?? "unsigned"}`);

/** What the dialog is titled: installing a version, or updating from one to another. */
function disclosureTitle({ method, asked }: Pending): string {
  const d = asked.disclosure ?? {};
  const name = d.title || asked.id;
  const update = method === "packages.update" ? d.update : undefined;
  return update ? t("packages.askUpdate", { name, from: update.from, version: asked.version }) : t("packages.askInstall", { name, version: asked.version });
}

/**
 * What the package would be granted, in the shell's dialog: only "Install" / "Update" here sends
 * the digest back. Asked again when what would be installed changed since it was shown.
 */
function Disclosure({ host, first, close, onError }: { host: HostApi; first: Pending; close: (done: Asked | null) => void; onError?: (e: unknown) => void }) {
  const t = useT();
  const [pending, setPending] = useState(first);
  const [busy, setBusy] = useState(false);
  // The offer to trust the publisher is the person's to take, here: installing waits on it.
  const [trusting, setTrusting] = useState(false);
  const consent = async () => {
    setBusy(true);
    try {
      const done = await host.call<Asked>(
        pending.method,
        pending.method === "packages.installFile"
          ? { path: pending.path, consent: pending.asked.digest, ...(pending.asked.disclosure?.trust_offer ? { trust_publisher: trusting } : {}) }
          : {
              id: pending.asked.id,
              version: pending.version,
              consent: pending.asked.digest,
              ...(pending.downgrade ? { allow_downgrade: true } : {}),
            },
      );
      // Something changed since it was shown: show what it is now.
      if (done.consent === "required") setPending({ ...pending, asked: done });
      else close(done);
    } catch (e) {
      if (onError) onError(e);
      else host.shell.notice(explainError(e), "error");
      close(null);
    } finally {
      setBusy(false);
    }
  };
  const { asked } = pending;
  const d = asked.disclosure ?? {};
  const update = pending.method === "packages.update" ? d.update : undefined;
  const offer = d.trust_offer;
  return (
    <>
      <DialogBody>
        <div data-testid="package-disclosure">
          {d.description ? <div className="hint">{d.description}</div> : null}
          <SettingsRow label={t("packages.publisher")} hint={asked.id}>
            <SettingsValue>{d.publisher ?? "—"}</SettingsValue>
          </SettingsRow>
          <SettingsRow label={t("packages.signature")}>
            <SettingsValue tone={d.trust === "unsigned" ? "err" : "ok"}>{offer ? t("packages.trust.offered") : trustText(d.trust)}</SettingsValue>
          </SettingsRow>
          {update?.downgrade ? (
            <div className="hint err" data-testid="package-downgrade">
              {t("packages.downgrade", { from: update.from, version: asked.version })}
            </div>
          ) : null}
          {offer ? (
            <div className="packages-offer" data-testid="package-trust-offer">
              <label>
                <input type="checkbox" data-testid="package-trust" checked={trusting} disabled={busy} onChange={(e) => setTrusting(e.target.checked)} />{" "}
                {t("packages.trust.offer", { publisher: offer.publisher })}
              </label>
              <div className="hint">{t("packages.trust.offerWhy")}</div>
              <div className="hint">{t("packages.trust.key", { key: offer.key })}</div>
              {trusting ? null : <div className="hint err">{t("packages.trust.needed")}</div>}
            </div>
          ) : null}
          <div className="hint">{update ? t("packages.asksMore") : t("packages.asks")}</div>
          <Lines lines={update ? update.added : d.lines ?? []} empty={t("packages.asksNothing")} />
          {update ? (
            <div className="hint">{t("packages.updateKeeps")}</div>
          ) : (
            <>
              <div className="hint">{d.ui_in_page ? t("packages.interfaceInPage") : t("packages.interfaceNone")}</div>
              <InlinePoints inline={d.inline} />
            </>
          )}
        </div>
      </DialogBody>
      <DialogFoot>
        <button type="button" className="btn outline" disabled={busy} onClick={() => close(null)}>
          {t("common.cancel")}
        </button>
        <button type="button" className="btn primary" data-testid="package-consent" disabled={busy || (!!offer && !trusting)} onClick={() => void consent()}>
          {update ? t("packages.consentUpdate") : t("packages.consentInstall")}
        </button>
      </DialogFoot>
    </>
  );
}

/** What `packages.installFile` answers once it installed. */
interface InstalledFile {
  id: string;
  version: string;
  title?: string | null;
  trust?: string;
}

/** Send a file up the bulk channel (`harnix.bulk.upload`): where it landed on the host. Over the hello's limit, refused here. */
export async function uploadFile(host: HostApi, file: File, limit: number | undefined): Promise<string> {
  if (limit && file.size > limit) throw new Error(t("composer.uploadTooLarge", { name: file.name, limit: (limit / 1048576).toFixed(0) }));
  const grant = await host.call<{ url: string; path: string }>("harnix.bulk.upload", { name: file.name, bytes: file.size });
  const response = await fetch(grant.url, { method: "POST", body: file });
  if (!response.ok) throw new Error(`${response.status} ${await response.text()}`);
  const answer = (await response.json().catch(() => ({}))) as { path?: string };
  return answer.path ?? grant.path;
}

type FileStatus =
  | { step: "uploading" | "reading" | "asking" }
  | { step: "installed"; name: string; version: string; trust?: string }
  | { step: "declined" }
  | { step: "failed"; error: string };

/**
 * A `.hxp` picked in the Extensions section: uploaded, disclosed (`packages.installFile {path,
 * ask}`), and installed only on "Install" in the disclosure's dialog; how it went is said under
 * the button. Mounted fresh for each file.
 */
export function FileInstaller({ host, file }: { host: HostApi; file: File }) {
  const t = useT();
  const reload = useSettingsReload();
  const hello = useHello();
  const limit = hello?.limits?.max_upload_bytes;
  const [status, setStatus] = useState<FileStatus>({ step: "uploading" });
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void (async () => {
      try {
        const path = await uploadFile(host, file, limit);
        setStatus({ step: "reading" });
        const asked = await host.call<Asked & Partial<InstalledFile>>("packages.installFile", { path, ask: true });
        let done = asked.consent === "required" ? null : (asked as InstalledFile);
        if (!done) {
          setStatus({ step: "asking" });
          const pending: Pending = { method: "packages.installFile", asked, path };
          const failure: { error?: unknown } = {};
          const consented = await host.dialogs.open<Asked>((close) => <Disclosure host={host} first={pending} close={close} onError={(e) => (failure.error = e)} />, {
            title: disclosureTitle(pending),
          });
          if ("error" in failure) throw failure.error;
          if (!consented) return setStatus({ step: "declined" });
          done = consented as unknown as InstalledFile;
        }
        setStatus({ step: "installed", name: done.title || done.id, version: done.version, trust: done.trust });
        reload();
      } catch (e) {
        setStatus({ step: "failed", error: explainError(e) });
      }
    })();
  }, []);
  const text = (() => {
    switch (status.step) {
      case "installed":
        return t("packages.file.installed", { name: status.name, version: status.version });
      case "failed":
        return t("packages.file.failed", { name: file.name, error: status.error });
      default:
        return t(`packages.file.${status.step}`, { name: file.name });
    }
  })();
  return (
    <div className={`hint${status.step === "failed" ? " err" : ""}`} data-testid="package-file-status" data-step={status.step} role={status.step === "failed" ? "alert" : undefined}>
      {text}
      {status.step === "installed" && status.trust ? ` · ${trustText(status.trust)}` : null}
    </div>
  );
}
