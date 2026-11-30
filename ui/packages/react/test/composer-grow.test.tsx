/** 输入框的高度：空的时候是一行，不跟着换行的占位符撑高；有字时按内容长。 */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ChatComposer, HarnixUiProvider, en, setLocale } from "../src";
import { FakeClient } from "./fake-client";

afterEach(cleanup);
setLocale("en");

function mount() {
  const server = new FakeClient();
  return render(
    <HarnixUiProvider client={server.asClient()} strings={en}>
      <ChatComposer
        state={null}
        send={async () => true}
        interrupt={() => undefined}
        sendMode="stop"
        disabled={false}
        placeholder="a placeholder long enough to wrap on a narrow screen"
        quickReplies={[]}
        commands={null}
        contextRing={null}
        options={null}
        attachments={false}
        voice={false}
        model="m"
      />
    </HarnixUiProvider>,
  );
}

describe("the composer's height", () => {
  it("stays one line while empty, whatever the placeholder's scroll height", () => {
    mount();
    const box = screen.getByTestId("conv-input") as HTMLTextAreaElement;
    Object.defineProperty(box, "scrollHeight", { configurable: true, get: () => 190 });
    fireEvent.change(box, { target: { value: "x" } });
    expect(box.style.height).toBe("190px");
    fireEvent.change(box, { target: { value: "" } });
    expect(box.style.height).toBe("auto");
  });
});
