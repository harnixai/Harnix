/**
 * A few options, one chosen: a `radiogroup`. Only the chosen one is a tab stop; ←/→ (and Home/End)
 * move to the next enabled option and choose it, the way a native radio group does.
 */

import type { KeyboardEvent, ReactNode } from "react";

import { cx, dataAttrs } from "./classes";
import { moveAmong } from "./roving";

export interface SegmentOption<V extends string = string> {
  value: V;
  label: ReactNode;
  disabled?: boolean;
  title?: string;
  testId?: string;
  /** Extra `data-*` attributes (the key without the prefix). */
  data?: Record<string, string>;
}

export interface SegmentedControlProps<V extends string = string> {
  value: V;
  options: SegmentOption<V>[];
  onChange: (value: V) => void;
  /** What a reader hears the group as. */
  label: string;
  size?: "sm" | "md";
  className?: string;
  testId?: string;
}

export function SegmentedControl<V extends string>({ value, options, onChange, label, size = "md", className, testId }: SegmentedControlProps<V>) {
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const to = moveAmong(event, '[role="radio"]', true);
    const enabled = options.filter((o) => !o.disabled);
    if (to >= 0 && enabled[to]) onChange(enabled[to]!.value);
  };
  const anyChosen = options.some((o) => o.value === value && !o.disabled);
  return (
    <div role="radiogroup" aria-label={label} className={cx("hx-segmented", size === "sm" && "hx-segmented-sm", className)} data-testid={testId} onKeyDown={keys}>
      {options.map((option, i) => {
        const on = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={on}
            disabled={option.disabled}
            title={option.title}
            tabIndex={on || (!anyChosen && i === 0) ? 0 : -1}
            className={cx("hx-segment", on && "on")}
            data-testid={option.testId}
            {...dataAttrs(option.data)}
            onClick={() => onChange(option.value)}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
