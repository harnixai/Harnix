/**
 * The engine's todo list (`TodoWrite`): each call carries the whole list, so the last call is the
 * list as it stands. Pure functions; the checklist and the dock over the composer are in `todo.tsx`.
 */

import type { Block, BlockOf } from "@harnix/core/state";

export type TodoState = "pending" | "active" | "done";

export interface TodoItem {
  text: string;
  /** What the item says while it is the one being done ("Running the tests"), when the list gave one. */
  doing?: string;
  state: TodoState;
}

/** The glyph a state is drawn with: ☐ to do, ◐ being done, ☑ done. */
export const TODO_GLYPH: Record<TodoState, string> = { pending: "☐", active: "◐", done: "☑" };

export const isTodoTool = (name: string): boolean => name === "TodoWrite";

/** The items of a `TodoWrite` input; null when it is not one (or has no list). */
export function todosOf(input: unknown): TodoItem[] | null {
  const list = (input as { todos?: unknown } | null | undefined)?.todos;
  if (!Array.isArray(list)) return null;
  const items: TodoItem[] = [];
  for (const raw of list) {
    const item = raw as { content?: unknown; subject?: unknown; activeForm?: unknown; status?: unknown } | null;
    const text = typeof item?.content === "string" ? item.content : typeof item?.subject === "string" ? item.subject : "";
    if (!text) continue;
    const status = item?.status;
    items.push({
      text,
      ...(typeof item?.activeForm === "string" && item.activeForm ? { doing: item.activeForm } : {}),
      state: status === "completed" || status === "done" ? "done" : status === "in_progress" || status === "active" ? "active" : "pending",
    });
  }
  return items;
}

export function todoProgress(items: readonly TodoItem[]): { done: number; total: number } {
  return { done: items.filter((i) => i.state === "done").length, total: items.length };
}

/** The item being done, as the list says it: its `activeForm`, else its text. */
export function todoNow(items: readonly TodoItem[]): string | null {
  const active = items.find((i) => i.state === "active");
  return active ? (active.doing ?? active.text) : null;
}

/** The list as the session's latest `TodoWrite` left it; null when it never wrote one. */
export function latestTodos(blocks: readonly Block[]): { block: BlockOf<"tool">; items: TodoItem[] } | null {
  for (let i = blocks.length - 1; i >= 0; i -= 1) {
    const block = blocks[i]!;
    if (block.kind !== "tool" || !isTodoTool(block.name)) continue;
    const items = todosOf(block.input);
    if (items) return { block, items };
  }
  return null;
}
