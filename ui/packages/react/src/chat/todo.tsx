/**
 * The todo list as the reader sees it: a checklist (in the `TodoWrite` row, expanded) and the dock
 * over the composer that keeps the latest list in view while the agent works.
 */

import { useState } from "react";
import type { Block } from "@harnix/core/state";
import { useT } from "../i18n/index";
import { Icon } from "./icons";
import { TODO_GLYPH, latestTodos, todoNow, todoProgress, type TodoItem } from "./todos";

/** ☐ ◐ ☑ with the item: the glyph is for the eye, the state is said to a screen reader. */
export function TodoList({ items }: { items: readonly TodoItem[] }) {
  const t = useT();
  return (
    <ul className="hx-todo-list" data-testid="conv-todo-list">
      {items.map((item, i) => (
        <li key={i} className="hx-todo-item" data-state={item.state}>
          <span className="hx-todo-glyph" role="img" aria-label={t(`chat.todo.${item.state}`)}>
            {TODO_GLYPH[item.state]}
          </span>
          <span className="hx-todo-text">{item.state === "active" ? (item.doing ?? item.text) : item.text}</span>
        </li>
      ))}
    </ul>
  );
}

/**
 * The latest list over the composer, foldable. A list that is all done goes once nothing is running:
 * it was the answer to "where is it up to", and that is no longer asked.
 */
export function TodoDock({ blocks, running }: { blocks: readonly Block[]; running: boolean }) {
  const t = useT();
  const [folded, setFolded] = useState(false);
  const latest = latestTodos(blocks);
  if (!latest || !latest.items.length) return null;
  const { done, total } = todoProgress(latest.items);
  if (done === total && !running) return null;
  const now = todoNow(latest.items);
  return (
    <div className="hx-todo-dock" data-testid="conv-todo-dock" data-state={folded ? "folded" : "open"}>
      <button
        type="button"
        className="hx-todo-head"
        data-testid="conv-todo-toggle"
        aria-expanded={!folded}
        onClick={() => setFolded((v) => !v)}
      >
        <b>{t("chat.todo.title")}</b>
        <span className="hx-todo-count hx-num">{t("chat.todo.progress", { done, total })}</span>
        {folded && now ? <span className="hx-todo-now hx-truncate">{now}</span> : null}
        <span className={`hx-cv-chev${folded ? "" : " open"}`} aria-hidden>
          <Icon.down />
        </span>
      </button>
      {folded ? null : <TodoList items={latest.items} />}
    </div>
  );
}
