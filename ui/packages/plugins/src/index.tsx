/**
 * @harnix/plugins — Agix plugins' part of the settings' Extensions section (the `plugins`
 * extension's interface): a group listing what is installed, each one switched on or off or removed,
 * and what it contributes to the interface; and the installer that takes a .zip from this machine.
 * The section itself is the settings package's; this package fills its two points and imports
 * nothing of it.
 */

import { useEffect, useRef, useState } from "react";
import { errorText } from "@harnix/core";
import { SettingsRow, SettingsSection, SettingsValue, t, useSettingsReload, useT, type HostApi, type Registry } from "@harnix/react";

/** The backend extension this is the interface of. */
export const extension = "plugins";

/** The points the settings package defines for its Extensions section, by name. */
const GROUP = "settings.extensions.group";
const INSTALLER = "settings.extensions.installer";

export function register(r: Registry, host: HostApi): void {
  r.register(GROUP, { id: "plugins", order: 30, render: () => <Plugins host={host} /> }, extension);
  r.register(
    INSTALLER,
    {
      id: "plugins",
      accepts: [".zip"],
      hint: () => t("settings.pluginInstallHint"),
      render: (file: File) => <Installer host={host} file={file} />,
    },
    extension,
  );
}

interface PluginList {
  available?: boolean;
  reason?: string;
  plugins?: { name: string; version?: string; enabled?: boolean; description?: string; script_faults?: string[] }[];
  contributes?: { plugin: string; ui?: { point: string; module: string }[]; inert?: string[]; notes?: string[] }[];
}

/* Plugins are Agix's. `PLUGINS_DISABLED` means this build carries no plugin subsystem at all, which
 * is a different fact from "nothing is installed", and is said as one. */
function Plugins({ host }: { host: HostApi }) {
  const t = useT();
  const reload = useSettingsReload();
  const act = (method: string, params: unknown) =>
    host
      .call(method, params)
      .then(reload)
      .catch((e: unknown) => host.shell.notice(errorText(e), "error"));
  return (
    <SettingsSection title={t("settings.plugins")} load={() => host.call<PluginList>("plugins.list", {})}>
      {(data) => {
        if (data.available === false) return <div className="hint">{data.reason || t("settings.pluginsUnavailable")}</div>;
        const plugins = data.plugins ?? [];
        return (
          <>
            {!plugins.length ? <div className="hint">{t("settings.pluginsNone")}</div> : null}
            {plugins.map((plugin) => {
              const contributes = (data.contributes ?? []).find((c) => c.plugin === plugin.name);
              return (
                <div key={plugin.name}>
                  <SettingsRow label={`${plugin.name} ${plugin.version ?? ""}`} hint={plugin.description ?? ""}>
                    <button
                      type="button"
                      className="btn sm outline"
                      onClick={() => void act(plugin.enabled ? "plugins.disable" : "plugins.enable", { name: plugin.name })}
                    >
                      {plugin.enabled ? t("settings.pluginDisable") : t("settings.pluginEnable")}
                    </button>
                    <button
                      type="button"
                      className="btn sm danger"
                      onClick={() => {
                        void host.dialogs.confirm(t("settings.pluginRemoveConfirm", { name: plugin.name }), { danger: true }).then((yes) => (yes ? act("plugins.uninstall", { name: plugin.name }) : undefined));
                      }}
                    >
                      {t("common.remove")}
                    </button>
                  </SettingsRow>
                  {(contributes?.ui ?? []).map((entry) => (
                    <SettingsRow key={entry.module} label={t("settings.pluginContributes")} hint={entry.module}>
                      <SettingsValue>{entry.point}</SettingsValue>
                    </SettingsRow>
                  ))}
                  {(contributes?.inert ?? []).map((reason) => (
                    <SettingsRow key={reason} label={t("settings.pluginInert")} hint={reason} />
                  ))}
                  {(contributes?.notes ?? []).map((note) => (
                    <SettingsRow key={note} label={t("settings.pluginNote")} hint={note} />
                  ))}
                  {(plugin.script_faults ?? []).map((fault) => (
                    <SettingsRow key={fault} label={t("settings.pluginFault")} hint={fault} />
                  ))}
                </div>
              );
            })}
          </>
        );
      }}
    </SettingsSection>
  );
}

/* Agix fetches packages itself and has no upload channel; this sends the .zip up the bulk channel
 * and asks the engine to install it from where it landed. The file is not opened on this side.
 * The engine owns the disclosure, so it comes after the install, with the plugin switched off. */
interface InstallStatus {
  text: string;
  disclosure?: string;
  /** Set when the package is installed but switched off: the name to enable it by. */
  disabled?: string;
}

function Installer({ host, file }: { host: HostApi; file: File }) {
  const t = useT();
  const reload = useSettingsReload();
  const [status, setStatus] = useState<InstallStatus | null>(null);
  const started = useRef(false);
  const act = (method: string, params: unknown) =>
    host
      .call(method, params)
      .then(reload)
      .catch((e: unknown) => host.shell.notice(errorText(e), "error"));
  // Once per picked file: the section mounts a fresh installer for each pick.
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void install(file);
  }, []);
  const install = async (file: File) => {
    setStatus({ text: t("settings.pluginUploading", { name: file.name }) });
    try {
      const grant = await host.call<{ url: string; path: string }>("plugins.upload", { name: file.name });
      const response = await fetch(grant.url, { method: "POST", body: file });
      if (!response.ok) throw new Error(await response.text());
      setStatus({ text: t("settings.pluginInstalling") });
      const result = await host.call<{ message?: string; enabled?: boolean; disclosure?: unknown }>("plugins.install", { path: grant.path, name: file.name });
      // The engine installs a package switched off; the person reads the disclosure first and enables it.
      const named = result.disclosure && typeof result.disclosure === "object" ? (result.disclosure as { plugin?: unknown }).plugin : undefined;
      const disabled = result.enabled === false && typeof named === "string" ? named : undefined;
      setStatus({
        text: result.enabled === false ? t("settings.pluginInstalledDisabled") : result.message || t("settings.pluginInstalled"),
        disclosure:
          result.disclosure == null ? undefined : typeof result.disclosure === "string" ? result.disclosure : JSON.stringify(result.disclosure, null, 2),
        disabled,
      });
      reload();
    } catch (e) {
      setStatus({ text: errorText(e) });
    }
  };
  if (!status) return null;
  return (
    <div className="hint" data-testid="plugin-install-status">
      {status.text}
      {status.disclosure ? <pre>{status.disclosure}</pre> : null}
      {status.disabled ? (
        <button
          type="button"
          className="btn sm outline"
          data-testid="plugin-enable-installed"
          onClick={() => {
            const name = status.disabled as string;
            void act("plugins.enable", { name }).then(() => setStatus({ text: t("settings.pluginEnabled", { name }) }));
          }}
        >
          {t("settings.pluginEnable")}
        </button>
      ) : null}
    </div>
  );
}
