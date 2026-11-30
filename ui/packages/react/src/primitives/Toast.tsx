/**
 * One line of the banner queue (the shell's `notice`): its tone, its words, how many wait behind
 * it, and a way to dismiss it. A live region: an error is announced at once (`alert`), anything
 * else when the reader is free (`status`). With nothing to say it is an empty region, so a reader
 * is told when the next words arrive.
 */

import type { ReactNode } from "react";

import { Glyph } from "../glyph";
import { useT } from "../i18n/index";
import { cx } from "./classes";

export type ToastTone = "info" | "warn" | "error" | "success";

export interface ToastProps {
  tone?: ToastTone;
  /** What it says; none: the region is empty (closed). */
  children?: ReactNode;
  /** How many more wait behind this one. */
  waiting?: number;
  onDismiss?: () => void;
  id?: string;
  className?: string;
  testId?: string;
}

export function Toast({ tone = "info", children, waiting = 0, onDismiss, id, className, testId }: ToastProps) {
  const t = useT();
  const open = children != null && children !== false;
  const error = tone === "error";
  return (
    <div
      id={id}
      className={cx("hx-toast", open && "on", className)}
      data-state={open ? "open" : "closed"}
      data-tone={open ? tone : undefined}
      data-testid={testId}
      role={error ? "alert" : "status"}
      aria-live={error ? "assertive" : "polite"}
      aria-atomic="true"
    >
      {open ? (
        <>
          <Glyph name="alert" className="hx-toast-glyph" />
          <span className="hx-toast-text">{children}</span>
          {waiting > 0 ? <span className="hx-toast-waiting">{t("primitives.toastWaiting", { count: waiting })}</span> : null}
          {onDismiss ? (
            <button type="button" className="hx-toast-close" title={t("primitives.dismiss")} aria-label={t("primitives.dismiss")} onClick={onDismiss}>
              <Glyph name="close" className="hx-toast-glyph" />
            </button>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
