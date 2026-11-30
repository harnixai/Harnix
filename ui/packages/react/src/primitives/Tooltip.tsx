/**
 * A short hint on a control: shown after a pause on hover, at once on keyboard focus, gone on
 * blur, leave and Escape. The hint is the control's description (`aria-describedby`), so a reader
 * hears it too; it is not the control's name, so give the control its own label. It takes no
 * pointer: moving onto it does not keep it open.
 */

import { cloneElement, useEffect, useId, useRef, useState, type ReactElement } from "react";

import { cx } from "./classes";

export interface TooltipProps {
  text: string;
  /** The one element it describes; it must take `aria-describedby`. */
  children: ReactElement<{ "aria-describedby"?: string }>;
  placement?: "top" | "bottom";
  /** Milliseconds of hovering before it shows (default 400). */
  delay?: number;
}

export function Tooltip({ text, children, placement = "top", delay = 400 }: TooltipProps) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const clear = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  };
  useEffect(() => clear, []);
  const hover = () => {
    clear();
    timer.current = setTimeout(() => setOpen(true), delay);
  };
  const hide = () => {
    clear();
    setOpen(false);
  };
  return (
    <span
      className="hx-tooltip-host"
      onMouseEnter={hover}
      onMouseLeave={hide}
      onFocus={() => {
        clear();
        setOpen(true);
      }}
      onBlur={hide}
      onKeyDown={(e) => {
        if (e.key === "Escape" && open) hide();
      }}
    >
      {cloneElement(children, { "aria-describedby": open ? id : children.props["aria-describedby"] })}
      {open ? (
        <span role="tooltip" id={id} className={cx("hx-tooltip", `hx-tooltip-${placement}`)}>
          {text}
        </span>
      ) : null}
    </span>
  );
}
