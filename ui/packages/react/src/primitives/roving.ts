import type { KeyboardEvent } from "react";

/**
 * Arrow keys, Home and End over the enabled stops of a group (`selector` finds them inside the
 * event's `currentTarget`): the one the key picks is focused, and its index is returned (-1: not a
 * key of the group's).
 */
export function moveAmong(event: KeyboardEvent<HTMLElement>, selector: string, horizontal = true): number {
  const stops = [...event.currentTarget.querySelectorAll<HTMLElement>(selector)].filter((el) => !el.hasAttribute("disabled") && el.getAttribute("aria-disabled") !== "true");
  const at = stops.indexOf(document.activeElement as HTMLElement);
  const forward = horizontal ? "ArrowRight" : "ArrowDown";
  const back = horizontal ? "ArrowLeft" : "ArrowUp";
  let to = -1;
  if (event.key === forward) to = (at + 1) % stops.length;
  else if (event.key === back) to = (at <= 0 ? stops.length : at) - 1;
  else if (event.key === "Home") to = 0;
  else if (event.key === "End") to = stops.length - 1;
  if (to < 0 || !stops.length) return -1;
  event.preventDefault();
  stops[to]!.focus();
  return to;
}
