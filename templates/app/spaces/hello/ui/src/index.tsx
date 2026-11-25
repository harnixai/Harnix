/**
 * The hello space's interface: one space, its centre the conversation, one right-column tab.
 * `scripts/build.sh` compiles every `spaces/<x>/ui/src/index.tsx` into the shell, which calls
 * `register` once it has connected (harnix/docs/harnix-ext.md §8.2, §22.2).
 *
 * With no backend, the space's sessions run on the `main` instance. When a backend extension draws
 * this space, declare it there (`r.space(SpaceDecl::new("hello")…)`), add it in `app/src/main.rs`,
 * and name it here, `export const extension = "<its id>"`, so this registers only while it is on.
 */

import { useHost, useT, type HostApi, type Registry } from "@harnix/react";

export function register(r: Registry, host: HostApi): void {
  // Words go through i18n, under keys of the space's own.
  r.strings("en", { "hello.title": "Hello", "hello.tab": "About", "hello.about": "A space of MyApp's own.", "hello.ask": "Ask the Agent", "hello.prompt": "Say hello." }, "hello");
  r.strings("zh-CN", { "hello.title": "你好", "hello.tab": "关于", "hello.about": "MyApp 自己的一个 space。", "hello.ask": "问 Agent", "hello.prompt": "打个招呼。" }, "hello");
  r.register(
    "space",
    {
      id: "hello",
      icon: "globe",
      order: 30,
      title: () => host.t("hello.title"),
      center: { mode: "chat" },
      details: { tabs: [{ id: "about", title: () => host.t("hello.tab"), render: () => <About /> }] },
    },
    "hello",
  );
}

/** The space's tab: a line, and a button that puts a question in the composer. */
function About() {
  const host = useHost();
  const t = useT();
  return (
    <div data-testid="hello-about">
      <p>{t("hello.about")}</p>
      <button type="button" className="btn sm outline" onClick={() => host.composer.insert(t("hello.prompt"))}>
        {t("hello.ask")}
      </button>
    </div>
  );
}
