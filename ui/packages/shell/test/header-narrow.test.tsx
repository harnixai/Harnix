/** The header at a narrow width: the pills' facts go into the title's menu; the theme button is named for a reader. */

import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import type { HarnixClient } from "@harnix/core";
import { HarnixUiProvider } from "@harnix/react";

import { Shell, narrowFacts } from "../src/Shell";
import { scriptedApp } from "./scripted";

afterEach(cleanup);

function headed(width: number) {
  const head = document.createElement("header");
  head.id = "head";
  Object.defineProperty(head, "clientWidth", { value: width });
  const button = document.createElement("button");
  head.appendChild(button);
  return button;
}

describe("the header's facts", () => {
  it("are said in the title's menu only when the header is too narrow to draw them", () => {
    expect(narrowFacts(headed(900), ["Sessions", "harnix"])).toBeUndefined();
    expect(narrowFacts(headed(390), ["Sessions", null, "harnix"])).toBe("Sessions · harnix");
    expect(narrowFacts(headed(390), [null, undefined])).toBeUndefined();
  });

  it("the theme button has a name, not only a title", () => {
    const { app } = scriptedApp();
    render(
      <HarnixUiProvider client={app.conn as HarnixClient}>
        <Shell app={app} />
      </HarnixUiProvider>,
    );
    expect(screen.getByTestId("theme-toggle").getAttribute("aria-label")).toBeTruthy();
  });
});
