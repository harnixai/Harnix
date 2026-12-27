import type { TestClient } from "@harnix/testkit";

export type View = { record: any; unmet: Record<string, any[]> };

/** Each test connects its own client. Keep that client for both the snapshot and the updates. */
export function waitForRun(client: () => TestClient, defaultTimeout = 60_000) {
  return async (run: string, ok: (v: View) => boolean, describe: string, timeout = defaultTimeout): Promise<View> => {
    const api = client();
    const sub = await api.call("harnix.topics.subscribe", { topic: "flow.run", params: { run } });
    let last: View | undefined = sub.value;
    if (last && ok(last)) return last;
    try {
      const frame = await api.waitFor((f) => {
        if (f.method !== "harnix.topic" || f.params.topic !== "flow.run" || f.params.params?.run !== run) return false;
        last = f.params.value;
        return !!last && ok(last);
      }, { timeout, describe: `${run}: ${describe}` });
      return frame.params.value;
    } catch (error) {
      if (!last) throw error;
      const stations = Object.entries(last.record.stations ?? {}).map(([name, station]: [string, any]) =>
        `${name}=${station.status}`);
      const message = error instanceof Error ? error.message : String(error);
      throw new Error(`${message} (status=${last.record.status}, ${stations.join(", ")})`, { cause: error });
    }
  };
}

// demo-task has no retries. An unmet command gate needs intervention and will never
// finish by waiting longer. Report the actual command failure while the view is available.
export async function finishedDemoTask(api: TestClient, run: string): Promise<View> {
  const until = waitForRun(() => api);
  const done = await until(run, (v) => v.record.status !== "active" || v.record.stations.check?.status === "unmet", "finishes");
  if (done.record.status !== "finished") {
    throw new Error(`${run} stopped at ${done.record.status}: ${JSON.stringify(done.unmet)}`);
  }
  return done;
}
