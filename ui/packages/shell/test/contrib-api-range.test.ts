/** A package module loads when its contribution API is in the shell's range, not only the newest. */

import { describe, expect, it } from "vitest";
import { CONTRIB_API_VERSION } from "@harnix/core/protocol";

import { CONTRIB_API_MIN, followModules, loadsApi } from "../src/packages";
import { scriptedApp } from "./scripted";

describe("the contribution API range", () => {
  it("takes the oldest and the newest, and refuses below and above", () => {
    expect(loadsApi(CONTRIB_API_MIN)).toBe(true);
    expect(loadsApi(CONTRIB_API_VERSION)).toBe(true);
    expect(loadsApi(CONTRIB_API_MIN - 1)).toBe(false);
    expect(loadsApi(CONTRIB_API_VERSION + 1)).toBe(false);
    expect(loadsApi(undefined)).toBe(false);
    expect(loadsApi(null)).toBe(false);
  });

  it("notes a module outside the range as not loaded, and leaves the ones inside to import", async () => {
    const { app } = scriptedApp();
    const entry = (module: string, api_version: number) => ({ plugin: "acme.notes", point: "space", module, api_version });
    await followModules(app, {
      contributions: [entry("/ext/acme.notes/ui/old.js", CONTRIB_API_MIN - 1), entry("/ext/acme.notes/ui/new.js", CONTRIB_API_VERSION + 1)],
    } as never);
    expect(app.registry.refusals().map((r) => r.id)).toEqual(["/ext/acme.notes/ui/old.js", "/ext/acme.notes/ui/new.js"]);
  });
});
