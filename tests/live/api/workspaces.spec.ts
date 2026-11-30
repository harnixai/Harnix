// Workspaces, archived sessions, preferences, search — the things Agix has no
// concept of, kept in Harnix's own directory.
//
// All of it registers through the contribution registry, so exercising it
// here also exercises that path.

import { rmSync } from "node:fs";
import { join } from "node:path";

import type { SessionRow } from "@harnix/core/protocol";
import { assert, defineSuite, finish, inconclusive, scratchDir } from "@harnix/testkit";

/** A row of `harnix-app.workspaces.list`. */
interface Workspace {
  id: string;
  [key: string]: unknown;
}

defineSuite("workspaces", { feature: "session-space" }, {
  tests: {
    "workspaces can be created, renamed, reordered and removed": async ({ backend, client }) => {
      const before = (await client.call("harnix-app.workspaces.list")).workspaces.length;

      const created = await client.call("harnix-app.workspaces.create", { path: client.project });
      assert(created.workspace?.id, "no workspace returned");
      const id = created.workspace.id;

      const renamed = await client.call("harnix-app.workspaces.update", { id, title: "renamed by a test" });
      assert(renamed.workspace.title === "renamed by a test", `title is ${renamed.workspace.title}`);

      const collapsed = await client.call("harnix-app.workspaces.update", { id, collapsed: true });
      assert(collapsed.workspace.collapsed === true, "collapse did not persist");

      await client.call("harnix-app.workspaces.remove", { id });
      const after = (await client.call("harnix-app.workspaces.list")).workspaces.length;
      assert(after === before, `${after} workspaces left, started with ${before}`);
    },

    "reordering moves the one named, relative to the anchor it names":
      async ({ client }) => {
        // This was a call with an `id` and nothing else, against a list with
        // one workspace in it — which moves that workspace to the end of a
        // list of one. It passed, it exercised the method, and it could not
        // have failed. Reordering needs three workspaces and an anchor before
        // it means anything.
        // Three distinct directories: a workspace is identified by its path,
        // and creating a second one on a path that already has one hands back
        // the existing row. Three creates on the same path make one
        // workspace, which is a list too short to reorder.
        const ids: string[] = [];
        const dirs: string[] = [];
        for (const name of ["reorder-a", "reorder-b", "reorder-c"]) {
          const dir = scratchDir(`harnix-${name}-`);
          dirs.push(dir);
          const made = await client.call("harnix-app.workspaces.create", { path: dir, title: name });
          assert(made.existed === false, `${name} reused an existing workspace`);
          ids.push(made.workspace.id);
        }
        const order = () => client.call("harnix-app.workspaces.list")
          .then(({ workspaces }) => workspaces.map((w: Workspace) => w.id).filter((i: string) => ids.includes(i)));

        const [a, b, c] = ids;
        assert((await order()).join() === [a, b, c].join(), "the three did not start in order");

        // Move the last one in front of the first.
        await client.call("harnix-app.workspaces.reorder", { id: c, before_id: a });
        assert((await order()).join() === [c, a, b].join(),
          `after moving c before a the order is ${(await order()).join()}`);

        // No anchor means the end — which is what the old call was doing
        // without anyone noticing, because the list was one long.
        await client.call("harnix-app.workspaces.reorder", { id: c });
        assert((await order()).join() === [a, b, c].join(),
          `after moving c to the end the order is ${(await order()).join()}`);

        // An anchor that does not exist puts it at the end rather than
        // failing: the caller's view of the list can be one change stale, and
        // refusing would make every reorder a read-then-write.
        await client.call("harnix-app.workspaces.reorder", { id: a, before_id: "no-such-workspace" });
        assert((await order()).join() === [b, c, a].join(),
          `with an unknown anchor the order is ${(await order()).join()}`);

        for (const id of ids) await client.call("harnix-app.workspaces.remove", { id });
        for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
      },

    "reordering something that is not there changes nothing": async ({ client }) => {
      const before = (await client.call("harnix-app.workspaces.list")).workspaces.map((w: Workspace) => w.id);
      const e = await client.refused("harnix-app.workspaces.reorder", { id: "no-such-workspace" });
      const after = (await client.call("harnix-app.workspaces.list")).workspaces.map((w: Workspace) => w.id);
      assert(before.join() === after.join(),
        `the list changed: ${before.join()} → ${after.join()}`);
      if (e) assert(e.message, "refused without saying why");
    },

    "creating a workspace on a path that is not a directory is refused": async ({ client }) => {
      const e = await client.refused("harnix-app.workspaces.create", { path: "/definitely/not/here" });
      assert(e, "a non-directory was accepted");
      assert(/director/i.test(e.message), `says "${e.message}"`);
    },

    "a rename comes back, not just succeeds": async ({ client }) => {
      // The version of this test that only checked the call succeeded passed
      // for weeks while the title went nowhere: the store was written and
      // nothing read it back. Asserting the write is asserting that a
      // function was called; asserting the read is asserting the feature.
      const created = await client.call("harnix.session.create", {});
      await client.call("harnix.session.rename",
        { session_id: created.session_id, title: "a name a person chose" });

      // The title is the engine's name for the session: the hub's list reads it back.
      const { sessions } = await client.call("harnix.sessions.list");
      const row = sessions.find((s: SessionRow) => s.session_id === created.session_id);
      assert(row, "the renamed session is not in the hub's list");
      assert(row.name === "a name a person chose", `the title came back as ${row.name}`);
      await finish(client, created.session_id);
    },

    "archiving comes back too": async ({ client }) => {
      const created = await client.call("harnix.session.create", {});
      await client.call("harnix-app.sessions.archive",
        { session_id: created.session_id, archived: true });
      let notes = await client.call("harnix-app.workspaces.list");
      assert(notes.sessions?.[created.session_id]?.archived === true,
        "an archived session does not read back as archived");

      await client.call("harnix-app.sessions.archive",
        { session_id: created.session_id, archived: false });
      notes = await client.call("harnix-app.workspaces.list");
      // The table holds only what is set: an un-archived session has no note, read as not archived.
      assert(!notes.sessions?.[created.session_id]?.archived,
        "un-archiving did not read back");
      await finish(client, created.session_id);
    },

    "the two halves of a session row can actually be joined": async ({ client }) => {
      // The hub holds sessions and the store holds the workspaces, and
      // neither knows about the other — so what a client needs is something
      // to join them on. This is the assertion that the split is usable,
      // rather than merely tidy.
      const created = await client.call("harnix.session.create", {});
      await client.call("harnix.session.attach", { session_id: created.session_id });

      const { sessions } = await client.call("harnix.sessions.list");
      const notes = await client.call("harnix-app.workspaces.list");
      const row = sessions.find((s: SessionRow) => s.session_id === created.session_id);
      assert(row, "the session is not in the hub's list");
      assert("project_root" in row, "the hub's row carries no project root to join a workspace on");
      assert(Array.isArray(notes.workspaces), "the store returns no workspaces to join against");
      await finish(client, created.session_id);
    },

    "the product says where its projects live, as hello does": async ({ client }) => {
      const { projects_dir } = await client.call("harnix-app.describe");
      assert(typeof projects_dir === "string" && projects_dir.length > 0, `projects_dir is ${projects_dir}`);
      const hello = await client.call("harnix.hello");
      assert(projects_dir === hello.shell.projects_dir,
        `describe says ${projects_dir}, hello says ${hello.shell.projects_dir}`);
    },

    "view preferences survive": async ({ client }) => {
      await client.call("harnix-app.prefs.set", { key: "grouping", value: "recent" });
      const { prefs } = await client.call("harnix-app.workspaces.list");
      assert(prefs.grouping === "recent", `prefs are ${JSON.stringify(prefs)}`);
    },

    "search finds a session by what was said in it, and says where": async ({ client, model, replay }) => {
      if (!model && !replay) inconclusive("no model and no recordings: nothing is said to search for");
      const created = await client.call("harnix.session.create", { options: { recorder: { name: "says-ready" } } });
      await client.call("harnix.session.attach", { session_id: created.session_id });
      await client.call("harnix.session.send", { session_id: created.session_id, message: "Say exactly: fixture ready" });
      await client.waitFor((f) => f.method === "harnix.turn_settled" && f.params.session_id === created.session_id,
        { timeout: 60_000, describe: "the turn to settle" });
      try {
        // The transcript is written after the turn settles: wait for it rather than for the clock.
        let hit = null;
        for (let i = 0; i < 50 && !hit; i += 1) {
          const { hits } = await client.call("harnix-app.search", { query: "fixture ready" });
          hit = hits.find((h: { session_id: string }) => h.session_id === created.session_id);
          if (!hit) await new Promise((r) => setTimeout(r, 100));
        }
        assert(hit, "the session that said it is not among the hits");
        assert(/fixture ready/i.test(hit.snippet), `the snippet is "${hit.snippet}"`);
        const one = await client.call("harnix-app.search", { query: "fixture ready", limit: 1 });
        assert(one.hits.length <= 1, `limit 1 gave ${one.hits.length} hits`);
        const missing = await client.refused("harnix-app.search", {});
        assert(missing, "a search without a query answered");
      } finally {
        await finish(client, created.session_id);
      }
    },

    "search answers on an empty corpus without failing": async ({ client }) => {
      const result = await client.call("harnix-app.search", { query: "nothing will match this" });
      assert(Array.isArray(result.hits), "no hits array");
      assert(result.hits.length === 0, `${result.hits.length} hits for a nonsense query`);
    },
  },
});
