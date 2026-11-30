/**
 * A package's card and module addresses: the card's Markdown body is a package's words, so its
 * links are drawn inert; a package's own module is fetched without the page's token on its address.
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

  it("keeps the token off a package's own module, and on the plugins' route", () => {
    const app = { credentialed: (p: string) => `${p}?token=t` } as unknown as App;
    expect(moduleUrl(app, "/ext/acme.notes/ui/index.js")).toBe("/ext/acme.notes/ui/index.js");
    expect(moduleUrl(app, "/ext/plugins/ui/p/index.js")).toBe("/ext/plugins/ui/p/index.js?token=t");
  });
});
