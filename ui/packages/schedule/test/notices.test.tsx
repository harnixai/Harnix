/** What the list says about a schedule file set aside, a schedule that stopped, and a zone assumed. */

import { act, cleanup, fireEvent } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { ScheduleList } from "../src/generated/schedule";
import { Registry, setLocale } from "@harnix/react";

import { AllSchedules, ScheduleStore, extension, register } from "../src/index";
import { schedule } from "./fixtures";
import { drawn, fakeHost, type Fake } from "./host";

afterEach(() => {
  cleanup();
  setLocale("en");
  try {
    globalThis.localStorage?.clear();
  } catch {
    // Not kept.
  }
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

function page(list: ScheduleList): { fake: Fake; view: ReturnType<typeof drawn> } {
  const fake = fakeHost(() => ({}));
  const r = new Registry();
  r.activate(extension, () => register(r, fake.host));
  r.settle();
  const store = new ScheduleStore(fake.host);
  fake.push("schedule.list", list);
  return { fake, view: drawn(fake, <AllSchedules host={fake.host} r={r} store={store} />) };
}

describe("what the list says", () => {
  it("tells that the schedules file was set aside, where, and can be dismissed for good", async () => {
    const { view } = page({ schedules: [], model: [], unreachable: [], set_aside: "/data/schedules.json.unread-1" });
    await settle();
    expect(view.getByTestId("schedule-set-aside").textContent).toContain("/data/schedules.json.unread-1");
    fireEvent.click(view.getByTestId("schedule-set-aside-dismiss"));
    expect(view.queryByTestId("schedule-set-aside")).toBeNull();
    cleanup();
    const again = page({ schedules: [], model: [], unreachable: [], set_aside: "/data/schedules.json.unread-1" });
    await settle();
    expect(again.view.queryByTestId("schedule-set-aside")).toBeNull();
    cleanup();
    const another = page({ schedules: [], model: [], unreachable: [], set_aside: "/data/schedules.json.unread-2" });
    await settle();
    expect(another.view.queryByTestId("schedule-set-aside")).not.toBeNull();
  });

  it("says why a schedule stopped, and that a zone is the machine's", async () => {
    const { view } = page({
      schedules: [
        schedule({ id: "a", title: "Stopped one", next_fire: undefined, stopped: "time zone unavailable: Nowhere/Else" }),
        schedule({ id: "b", title: "Assumed zone", time_zone_assumed: true }),
        schedule({ id: "c", title: "Plain" }),
      ],
      model: [],
      unreachable: [],
    });
    await settle();
    const rows = Object.fromEntries(view.getAllByTestId("schedule-row").map((el) => [el.dataset.schedule, el]));
    expect(rows.a!.querySelector("[data-testid=schedule-stopped]")?.textContent).toContain("Nowhere/Else");
    expect(rows.b!.querySelector("[data-testid=schedule-zone-assumed]")).not.toBeNull();
    expect(rows.c!.querySelector("[data-testid=schedule-stopped]")).toBeNull();
    expect(rows.c!.querySelector("[data-testid=schedule-zone-assumed]")).toBeNull();
  });
});
