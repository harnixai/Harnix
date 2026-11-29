/** 输入框的 `/` 菜单：命令在人打了 `/` 之后才到（贡献点要问后端），菜单那时打开；打开着的菜单跟着新列表。 */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { type ChatCommand, ChatComposer, HarnixUiProvider, en, setLocale } from "../src";
import { FakeClient } from "./fake-client";

afterEach(cleanup);
setLocale("en");

function composer(server: FakeClient, commands: ChatCommand[] | null) {
  return (
    <HarnixUiProvider client={server.asClient()} strings={en}>
      <ChatComposer
        state={null}
        send={async () => true}
        interrupt={() => undefined}
        sendMode="stop"
        disabled={false}
        placeholder=""
        quickReplies={[]}
        commands={commands}
        contextRing={null}
        options={null}
        attachments={false}
        voice={false}
        model="m"
      />
    </HarnixUiProvider>
  );
}

describe("the / menu", () => {
  it("opens when the commands arrive after the / was typed, and follows a new list", () => {
    const server = new FakeClient();
    const view = render(composer(server, []));
    const input = screen.getByTestId("conv-input") as HTMLTextAreaElement;
    input.focus();
    fireEvent.change(input, { target: { value: "/" } });
    expect(screen.queryByTestId("conv-menu")).toBeNull();

    view.rerender(composer(server, [{ name: "compact", description: "compact" }]));
    expect(screen.getAllByTestId("conv-menu-item").map((n) => n.getAttribute("data-id"))).toEqual(["compact"]);
    view.rerender(composer(server, [{ name: "compact" }, { name: "clear" }]));
    expect(screen.getAllByTestId("conv-menu-item").map((n) => n.getAttribute("data-id"))).toEqual(["compact", "clear"]);
  });

  it("goes on after a command's name and a blank when the commands with words arrive then", () => {
    const server = new FakeClient();
    const view = render(composer(server, [{ name: "flow" }]));
    const input = screen.getByTestId("conv-input") as HTMLTextAreaElement;
    input.focus();
    fireEvent.change(input, { target: { value: "/flow " } });
    expect(screen.queryByTestId("conv-menu")).toBeNull();
    view.rerender(composer(server, [{ name: "flow" }, { name: "flow review" }]));
    expect(screen.getAllByTestId("conv-menu-item").map((n) => n.getAttribute("data-id"))).toEqual(["flow review"]);
  });

  it("stays shut when the commands arrive and no / is being typed", () => {
    const server = new FakeClient();
    const view = render(composer(server, []));
    const input = screen.getByTestId("conv-input") as HTMLTextAreaElement;
    input.focus();
    fireEvent.change(input, { target: { value: "hello" } });
    view.rerender(composer(server, [{ name: "compact" }]));
    expect(screen.queryByTestId("conv-menu")).toBeNull();
  });
});
