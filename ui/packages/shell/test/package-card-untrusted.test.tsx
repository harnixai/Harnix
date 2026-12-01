/**
 * A package's card and module addresses: the card's Markdown body is a package's words, so its
 * links are drawn inert; no module is fetched with the page's token on its address.
 */

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider, Registry } from "@harnix/react";

import { App } from "../src/app";
import { InlineCard } from "../src/inline/Card";
import { moduleUrl } from "../src/packages";

afterEach(cleanup);

describe("what a package puts on the page", () => {
  it("draws a card's body with its links inert", () => {
    const client = { status: "open", onNotification: () => () => undefined, onStatus: () => () => undefined } as unknown as HarnixClient;
    const app = new App(client, new Registry());
    const owner = { id: "acme.notes", title: "Notes", trust: "store", running: true, inline: {} };
    const decl = { kind: "note", title: "T", body: "see [here](https://example.com/x)" } as never;
    const { container } = render(
      <HarnixUiProvider client={client}>
        <InlineCard app={app} owner={owner as never} decl={decl} entry={{ id: "1", payload: {} }} />
      </HarnixUiProvider>,
    );
    const body = container.querySelector('[data-testid="package-card-body"]')!;
    expect(body.querySelector("a")).toBeNull();
    expect(body.textContent).toContain("https://example.com/x");
  });

  it("imports a package's own module and a plugin's by their bare address: the token is never on it", () => {
    // The plugins' route is admitted by the page's session cookie (HttpOnly, SameSite=Strict).
    for (const module of ["/ext/acme.notes/ui/index.js", "/ext/plugins/ui/p/index.js"]) {
      expect(moduleUrl(module)).toBe(module);
      expect(moduleUrl(module)).not.toMatch(/[?&](token|credential)=/);
    }
  });
});
