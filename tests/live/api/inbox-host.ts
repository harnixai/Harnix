import { join } from "node:path";
import { SHOWCASE_ID as owner, variant } from "./packages-host";

export const reviewSpace = owner + ".review";
export const review = { id: "SR-7", title: "Review SR-7", revision: 1, space: reviewSpace, location: { object: "SR-7", revision: 3 } };

/** Real installed guest, with no dependency on the native helper or a model. */
export function reviewApp(dir: string) {
  return variant(join(dir, "reviews.hxp"), (entries) => {
    const manifest = entries.get("harnix-ext.toml")!.toString("utf8")
      .replace("calls = [", 'calls = ["packages.inbox.upsert", "packages.inbox.withdraw", "packages.inbox.resolve", "packages.inbox.list", "flow.start", "flow.cancel", ')
      .replace('page = "frame/index.html"', 'page = "frame/review.html"');
    entries.set("harnix-ext.toml", Buffer.from(manifest + `
[[method]]
name = "review.queue"
[[method]]
name = "review.update"
[[method]]
name = "workflow.call"
[[surface]]
point = "space"
id = "review"
space = "${reviewSpace}"
page = "frame/review.html"
title = "Review desk"
center = "hidden"
`));
    entries.set("ui/frame/review.html", Buffer.from('<!doctype html><script src="vendor/harnix-ext-sdk.js"></script><body><output>empty</output><script src="review.js"></script>'));
    entries.set("ui/frame/review.js", Buffer.from(`
      HarnixExt.connect().then(ext => {
        window.ext = ext;
        const button = (text, fn) => {
          const button = document.createElement("button");
          button.textContent = text;
          button.onclick = () => fn().catch(e => { document.querySelector("output").textContent = e.message; });
          document.body.append(button);
        };
        const go = (object, revision, slow = false) => ext.spaces.switch("${reviewSpace}", { location: { object, revision, slow } });
        button("First review", () => go("A", 1));
        button("Next review", () => go("B", 2));
        button("Race", () => Promise.all([go("old", 1, true), go("new", 3)]));
        button("Plain", () => ext.spaces.switch("${reviewSpace}"));
        button("Resolve", () => ext.call("${owner}.review.update", { action: "resolve", item: { id: "SR-7", revision: 2 } }));
        button("Queue", () => ext.call("${owner}.review.queue", ${JSON.stringify(review)}));
        ext.spaces.onNavigate(async ({ location, signal }) => {
          if (location.slow) {
            await new Promise(r => setTimeout(r, 400));
            document.body.dataset.slow = signal.aborted ? "aborted" : "active";
          }
          if (!signal.aborted) document.querySelector('output').textContent = location.object + '/' + location.revision;
        });
      });
    `));
  });
}
