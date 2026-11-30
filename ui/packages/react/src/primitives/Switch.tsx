/**
 * An on/off switch: a button with `role="switch"` and `aria-checked`, Space and Enter flip it (what
 * a button does). Name it with `aria-label` or `labelledBy`, or give it children as its label.
 */

import type { ReactNode } from "react";

import { cx } from "./classes";

export interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  "aria-label"?: string;
  labelledBy?: string;
  id?: string;
  className?: string;
  testId?: string;
  children?: ReactNode;
}

export function Switch({ checked, onChange, disabled, id, className, testId, labelledBy, children, ...rest }: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      id={id}
      aria-checked={checked}
      aria-label={rest["aria-label"]}
      aria-labelledby={labelledBy}
      disabled={disabled}
      className={cx("hx-switch", className)}
      data-testid={testId}
      onClick={() => onChange(!checked)}
    >
      <span className="hx-switch-track" aria-hidden="true">
        <span className="hx-switch-thumb" />
      </span>
      {children != null ? <span className="hx-switch-label">{children}</span> : null}
    </button>
  );
}
