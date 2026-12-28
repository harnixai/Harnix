/**
 * @harnix/packages — the `packages` extension's interface: the group of the settings' Extensions
 * section where extension packages are installed from the store, updated, consented to, switched,
 * uninstalled and cleared, and the section's installer of a `.hxp` from this machine (the section
 * is the settings package's: this fills its two points); and how each one
 * runs (`PackagesTab`: its state, calls, a process's last lines of stderr), a block of the settings'
 * diagnostics (`settings.section` `within: "diagnostics"`).
 */

import { t, type HostApi, type Registry } from "@harnix/react";

import { PackagesTab } from "./console.tsx";
import { registerPackagesStrings } from "./strings.ts";
import { FileInstaller, PackagesSettings } from "./settings.tsx";
import "./packages.css";

export { PackagesTab } from "./console.tsx";

/** The backend extension this is the interface of. */
export const extension = "packages";

/** The diagnostics' block of the packages as they run: what `host.settings.open` names to show it. */
export const RUNTIME = "packages.runtime";

export { STRINGS, STRINGS_OWNER, registerPackagesStrings } from "./strings.ts";

export function register(r: Registry, host: HostApi): void {
  registerPackagesStrings(r);
  r.register("settings.extensions.group", { id: "packages", order: 20, render: () => <PackagesSettings host={host} /> }, extension);
  r.register(
    "settings.extensions.installer",
    { id: "packages", accepts: [".hxp", ".hxext"], hint: () => t("packages.file.hint"), render: (file: File) => <FileInstaller host={host} file={file} /> },
    extension,
  );
  r.register("settings.section", { id: RUNTIME, within: "diagnostics", label: () => t("packages.runtime"), render: () => <PackagesTab host={host} /> }, extension);
}
