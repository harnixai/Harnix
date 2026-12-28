import { expect, test } from "@harnix/testkit";
import { SHOWCASE_ID as id } from "../api/packages-host";
import { withSidecar } from "../api/sidecar-host";
import { open, openSettings, settingsSection, watchConsole } from "./page";

const tags = { tag: ["@feature:packages", "@layer:ui"] };
for (const unrestricted of [false, true]) {
  test(`project access is explicit, scoped and revocable (unrestricted=${unrestricted})`, tags, async ({ page }) => {
    test.skip(process.platform !== "darwin", "macOS native target");
    await withSidecar(true, unrestricted, async ({ api, backend, project, sha256 }) => {
      const errors = watchConsole(page);
      await open(page, backend.url);
      await openSettings(page);
      await settingsSection(page, "extensions").click();
      const row = page.locator(`[data-testid="package-installed"][data-package="${id}"]`);
      const demo = row.locator('[data-testid="native-access"][data-program="demo"]');
      await expect(row.getByTestId("package-permissions")).toContainText(sha256);
      const allow = demo.getByTestId("native-authorize");
      const path = demo.getByRole("textbox");
      await path.fill("relative");
      await expect(allow).toBeDisabled();
      await path.fill(project);
      await expect(allow).toBeEnabled();
      const full = demo.getByRole("checkbox");
      if (unrestricted) {
        await expect(full).not.toBeChecked();
        await full.check();
      } else await expect(full).toHaveCount(0);
      const call = (input: object) => api.call(`${id}.native.call`, { input });
      expect(await call({ action: "list" })).toEqual([]);
      await allow.click();
      await expect(demo.getByTestId("native-revoke")).toBeVisible();
      const grants = await call({ action: "list" });
      expect(grants).toMatchObject([{ program: "demo", sha256, unrestricted, handle: null }]);
      const grant = grants[0].grant;
      const { handle } = await call({ action: "open", grant });
      expect(await call({ action: "invoke", grant, handle, method: "probe" })).toMatchObject({
        state: "done", result: { write: 1, outside: unrestricted, escape: Number(unrestricted) },
      });
      await demo.getByTestId("native-revoke").click();
      await expect.poll(() => call({ action: "list" })).toEqual([]);
      await api.refused(`${id}.native.call`, { input: { action: "status", grant, handle } });
      await expect(demo.getByTestId("native-revoke")).toHaveCount(0);
      expect(errors).toEqual([]);
    });
  });
}
