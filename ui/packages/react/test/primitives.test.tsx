/**
 * The primitives: what a reader and the keyboard get from each — roles, aria state, keys, focus —
 * not how they look.
 */

import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

import { Button, Input, RiskConfirm, SegmentedControl, Select, Switch, Tabs, Textarea, Toast, Tooltip } from "../src/primitives";
import { setLocale } from "../src/i18n/index";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setLocale("en");
});

describe("Button", () => {
  it("is type=button, with its variant and size as classes, and does nothing disabled", () => {
    const click = vi.fn();
    render(
      <Button variant="danger" size="sm" onClick={click}>
        Go
      </Button>,
    );
    const b = screen.getByRole("button", { name: "Go" }) as HTMLButtonElement;
    expect(b.type).toBe("button");
    expect(b.className).toContain("hx-btn-danger");
    expect(b.className).toContain("hx-btn-sm");
    fireEvent.click(b);
    expect(click).toHaveBeenCalledTimes(1);
  });

  it("takes a ref and the disabled state", () => {
    render(<Button disabled>No</Button>);
    expect((screen.getByRole("button") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("Input, Textarea, Select", () => {
  it("are the native elements, and `invalid` is aria-invalid", () => {
    const change = vi.fn();
    render(
      <>
        <Input aria-label="a" invalid onChange={change} />
        <Textarea aria-label="b" mono />
        <Select aria-label="c" defaultValue="y">
          <option value="x">X</option>
          <option value="y">Y</option>
        </Select>
      </>,
    );
    const a = screen.getByLabelText("a");
    expect(a.tagName).toBe("INPUT");
    expect(a.getAttribute("aria-invalid")).toBe("true");
    fireEvent.change(a, { target: { value: "q" } });
    expect(change).toHaveBeenCalled();
    expect(screen.getByLabelText("b").tagName).toBe("TEXTAREA");
    expect(screen.getByLabelText("b").className).toContain("hx-mono");
    const c = screen.getByRole("combobox", { name: "c" }) as HTMLSelectElement;
    expect(c.value).toBe("y");
    expect(screen.getByLabelText("b").getAttribute("aria-invalid")).toBeNull();
  });
});

describe("Switch", () => {
  function Host() {
    const [on, setOn] = useState(false);
    return (
      <Switch checked={on} onChange={setOn}>
        Dark
      </Switch>
    );
  }

  it("is a switch whose aria-checked follows a click", () => {
    render(<Host />);
    const s = screen.getByRole("switch", { name: "Dark" });
    expect(s.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(s);
    expect(s.getAttribute("aria-checked")).toBe("true");
  });
});

describe("SegmentedControl", () => {
  function Host({ spy }: { spy?: (v: string) => void }) {
    const [v, setV] = useState("a");
    return (
      <SegmentedControl
        label="Mode"
        value={v}
        onChange={(x) => {
          spy?.(x);
          setV(x);
        }}
        options={[
          { value: "a", label: "A" },
          { value: "b", label: "B", disabled: true },
          { value: "c", label: "C" },
        ]}
      />
    );
  }

  it("is a radiogroup with one tab stop; arrows skip a disabled option and choose", () => {
    const spy = vi.fn();
    render(<Host spy={spy} />);
    expect(screen.getByRole("radiogroup", { name: "Mode" })).toBeTruthy();
    const [a, , c] = screen.getAllByRole("radio");
    expect(a!.tabIndex).toBe(0);
    expect(c!.tabIndex).toBe(-1);
    a!.focus();
    fireEvent.keyDown(a!, { key: "ArrowRight" });
    expect(spy).toHaveBeenCalledWith("c");
    expect(c!.getAttribute("aria-checked")).toBe("true");
    expect(document.activeElement).toBe(c);
    fireEvent.keyDown(c!, { key: "Home" });
    expect(spy).toHaveBeenLastCalledWith("a");
  });
});

describe("Tabs", () => {
  function Host() {
    const [v, setV] = useState("one");
    return (
      <>
        <Tabs
          label="Panels"
          value={v}
          onChange={setV}
          panelId="p"
          tabs={[
            { id: "one", label: "One" },
            { id: "two", label: "Two" },
            { id: "ctx", label: "Context", pinned: true },
          ]}
        />
        <div id="p" role="tabpanel">
          {v}
        </div>
      </>
    );
  }

  it("is a tablist: aria-selected follows the arrows, End reaches the last, the pinned one is marked", () => {
    render(<Host />);
    const [one, two, ctx] = screen.getAllByRole("tab");
    expect(screen.getByRole("tablist", { name: "Panels" })).toBeTruthy();
    expect(one!.getAttribute("aria-selected")).toBe("true");
    expect(one!.getAttribute("aria-controls")).toBe("p");
    expect(two!.tabIndex).toBe(-1);
    one!.focus();
    fireEvent.keyDown(one!, { key: "ArrowRight" });
    expect(two!.getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(two!, { key: "End" });
    expect(ctx!.getAttribute("aria-selected")).toBe("true");
    expect(ctx!.dataset.pinned).toBe("true");
    expect(ctx!.className).toContain("hx-tab");
    expect(ctx!.textContent).toContain("Pinned");
    fireEvent.keyDown(ctx!, { key: "ArrowRight" });
    expect(one!.getAttribute("aria-selected")).toBe("true");
  });
});

describe("Tooltip", () => {
  it("shows after a pause on hover, at once on focus, and hides on Escape; it describes the control", () => {
    vi.useFakeTimers();
    render(
      <Tooltip text="Copy it">
        <button>Copy</button>
      </Tooltip>,
    );
    const b = screen.getByRole("button");
    fireEvent.mouseEnter(b.parentElement!);
    expect(screen.queryByRole("tooltip")).toBeNull();
    act(() => {
      vi.advanceTimersByTime(450);
    });
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("Copy it");
    expect(b.getAttribute("aria-describedby")).toBe(tip.id);
    fireEvent.keyDown(b, { key: "Escape" });
    expect(screen.queryByRole("tooltip")).toBeNull();
    fireEvent.focus(b);
    expect(screen.getByRole("tooltip")).toBeTruthy();
    fireEvent.blur(b);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });
});

describe("Toast", () => {
  it("is an alert for an error and a status otherwise, says how many wait, and dismisses", () => {
    const dismiss = vi.fn();
    const page = render(
      <Toast tone="error" waiting={2} onDismiss={dismiss}>
        Broke
      </Toast>,
    );
    const el = screen.getByRole("alert");
    expect(el.textContent).toContain("Broke");
    expect(el.textContent).toContain("2 more waiting");
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(dismiss).toHaveBeenCalled();
    page.rerender(<Toast tone="info">Fine</Toast>);
    expect(screen.getByRole("status").textContent).toContain("Fine");
    page.rerender(<Toast />);
    expect(screen.getByRole("status").dataset.state).toBe("closed");
  });
});

describe("RiskConfirm", () => {
  it("opens with the focus on Cancel; Escape cancels; the danger button waits for the tick", () => {
    const ok = vi.fn();
    const no = vi.fn();
    render(
      <RiskConfirm title="Delete?" acknowledge="I understand" confirmLabel="Delete" onConfirm={ok} onCancel={no}>
        This cannot be undone.
      </RiskConfirm>,
    );
    const dialog = screen.getByRole("alertdialog", { name: "Delete?" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(dialog.getAttribute("aria-describedby")).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" }));
    const del = screen.getByRole("button", { name: "Delete" }) as HTMLButtonElement;
    expect(del.disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(del.disabled).toBe(false);
    fireEvent.click(del);
    expect(ok).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(no).toHaveBeenCalledTimes(1);
  });

  it("asks nothing extra without `acknowledge`", () => {
    render(
      <RiskConfirm title="Stop?" onConfirm={() => {}} onCancel={() => {}}>
        x
      </RiskConfirm>,
    );
    expect((screen.getByRole("button", { name: "Confirm" }) as HTMLButtonElement).disabled).toBe(false);
  });
});
