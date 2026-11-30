/**
 * Settings → Extensions: every extension of this Harnix in one list, in groups.
 *
 * Built in: the extensions compiled into the product, read from hello, nothing to do with them.
 * The other groups belong to the packages that know them — extension packages, Agix plugins — and
 * arrive through `settings.extensions.group`; this package imports neither. One "Install…" button
 * takes a file and hands it to whichever installer registered at `settings.extensions.installer`
 * accepts that file's suffix, and that installer's own flow (its disclosure, its consent) runs
 * as it always did. A group or installer whose package is not in the build is simply absent.
 */

import { useRef, useState, type ReactNode } from "react";
import { DICTIONARIES, SettingsRow, SettingsValue, t as translate, useContributions, useHello, useT, Button, type HostApi, type Registry } from "@harnix/react";

/** A group of the list: what a package shows of the extensions it manages. */
export interface ExtensionGroup {
  id: string;
  /** Where it goes in the list; 100 when absent. */
  order?: number;
  render(): ReactNode;
}

/** A way to install a file: the suffixes it takes, and the flow that runs once one is picked. */
export interface ExtensionInstaller {
  id: string;
  /** Lowercase suffixes with the dot, such as `.zip`. */
  accepts: string[];
  /** What the person should know before picking one. */
  hint?(): string;
  /** Mounted fresh for each picked file; it carries the install through and says how it went. */
  render(file: File): ReactNode;
}

export const GROUP = "settings.extensions.group";
export const INSTALLER = "settings.extensions.installer";

/** The two points, defined by the settings extension. */
export function definePoints(r: Registry): void {
  r.definePoint(GROUP, { kind: "render" });
  r.definePoint(INSTALLER, { kind: "register" });
}

export function ExtensionsSection({ host, registry }: { host: HostApi; registry: Registry }) {
  const t = useT();
  const groups = [...useContributions<ExtensionGroup>(GROUP, registry)].sort((a, b) => (a.order ?? 100) - (b.order ?? 100));
  const installers = useContributions<ExtensionInstaller>(INSTALLER, registry);
  const pick = useRef<HTMLInputElement>(null);
  const [picked, setPicked] = useState<{ installer: ExtensionInstaller; file: File; n: number } | null>(null);
  const suffixes = installers.flatMap((i) => i.accepts);
  const choose = (file: File) => {
    const name = file.name.toLowerCase();
    const installer = installers.find((i) => i.accepts.some((s) => name.endsWith(s)));
    if (!installer) return host.shell.notice(t("extensions.unsupported", { accepts: suffixes.join(", ") }), "error");
    setPicked((was) => ({ installer, file, n: (was?.n ?? 0) + 1 }));
  };
  return (
    <>
      {installers.length ? (
        <div>
          <input
            ref={pick}
            type="file"
            accept={suffixes.join(",")}
            hidden
            data-testid="extension-file"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) choose(file);
            }}
          />
          <Button size="sm" data-testid="extension-install" onClick={() => pick.current?.click()}>
            {t("extensions.install")}
          </Button>
          {/* One line: what the installers say of themselves, or the plain one when none says anything. */}
          <div className="hint" data-testid="extension-install-hint">
            {installers.map((i) => i.hint?.()).filter(Boolean).join(" ") || t("extensions.installHint", { accepts: suffixes.join(", ") })}
          </div>
          {/* Outside the groups: they reload after an install, and the status must outlive that. */}
          {picked ? <div key={picked.n}>{picked.installer.render(picked.file)}</div> : null}
        </div>
      ) : null}
      <BuiltIn />
      {groups.map((g) => (
        <div key={g.id} data-testid="extensions-group" data-group={g.id}>
          {g.render()}
        </div>
      ))}
    </>
  );
}

/** A built-in extension's name and one line on what it is for: the page's own words, the id where it has none. */
export function builtInName(id: string): string {
  const key = `extensions.name.${id}`;
  return key in DICTIONARIES.en ? translate(key) : id;
}

export function builtInAbout(id: string): string | undefined {
  const key = `extensions.about.${id}`;
  return key in DICTIONARIES.en ? translate(key) : undefined;
}

/** The extensions linked into the product, as hello lists them. */
function BuiltIn() {
  const t = useT();
  const hello = useHello();
  const own = (hello?.extensions ?? []).filter((e) => e.trust === "origin");
  return (
    <div data-testid="extensions-group" data-group="built-in">
      <h3>{t("extensions.builtIn")}</h3>
      <div>
        {!hello ? <div className="hint">{t("common.loading")}</div> : null}
        {hello && !own.length ? <div className="hint">{t("extensions.builtInNone")}</div> : null}
        {own.map((e) => (
          <div key={e.id} data-testid="extension-builtin" data-extension={e.id}>
            <SettingsRow label={builtInName(e.id)} hint={[e.version, builtInAbout(e.id) ?? t("extensions.builtInPart")].filter(Boolean).join(" · ")}>
              <SettingsValue tone={e.enabled ? "ok" : undefined}>{e.enabled ? t("packages.enabled") : t("packages.disabled")}</SettingsValue>
            </SettingsRow>
          </div>
        ))}
      </div>
    </div>
  );
}
