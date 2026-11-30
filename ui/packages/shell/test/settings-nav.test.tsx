/** The settings panel's nav: three titled groups, a search that narrows it, one close button, the focus on the section opened. */

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";

import { navGroupOf, openSettings } from "../src/settings";
import { scriptedApp } from "./scripted";

afterEach(cleanup);

function drawn(app: ReturnType<typeof scriptedApp>["app"]) {
  return render(<>{app.snapshot.modal?.content}</>);
}

const sections = (container: HTMLElement) => [...container.querySelectorAll('[data-testid="settings-nav"] [data-section]')].map((b) => b.getAttribute("data-section"));

describe("the settings nav", () => {
  it("groups the sections: personal, the engine and its models, then the extensions and diagnostics", () => {
    expect(["general", "shortcuts"].map(navGroupOf)).toEqual(["personal", "personal"]);
    expect(["models", "permissions", "scenes"].map(navGroupOf)).toEqual(["engine", "engine", "engine"]);
    expect(["extensions", "diagnostics", "about", "acme.keys"].map(navGroupOf)).toEqual(["extensions", "extensions", "extensions", "extensions"]);
    const { app } = scriptedApp();
    app.registry.register("settings.section", { id: "acme.keys", label: () => "Keys", render: () => <p>keys</p> }, "acme");
    openSettings(app);
    const page = drawn(app).container;
    const groups = [...page.querySelectorAll<HTMLElement>('[data-testid="settings-nav"] .nav-group')].map((g) => g.dataset.group);
    expect(groups).toEqual(["personal", "extensions"]);
    expect(page.querySelector('[data-group="extensions"] [data-section="acme.keys"]')).not.toBeNull();
  });

  it("narrows to the sections whose name matches the search, and says when none does", () => {
    const { app } = scriptedApp();
    openSettings(app);
    const view = drawn(app);
    const search = view.getByTestId("settings-search") as HTMLInputElement;
    fireEvent.change(search, { target: { value: "shortcut" } });
    expect(sections(view.container)).toEqual(["shortcuts"]);
    fireEvent.change(search, { target: { value: "zzzz" } });
    expect(sections(view.container)).toEqual([]);
    expect(view.getByTestId("settings-search-none")).toBeTruthy();
  });

  it("has no close button of its own (the panel's header has it) and marks the opened section for the first focus", () => {
    const { app } = scriptedApp();
    openSettings(app, "shortcuts");
    const view = drawn(app);
    expect(view.container.querySelector(".foot")).toBeNull();
    expect(view.container.querySelector("[data-autofocus]")?.getAttribute("data-section")).toBe("shortcuts");
  });
});
