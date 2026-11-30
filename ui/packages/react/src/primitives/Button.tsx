/**
 * The button: four looks (primary, secondary, ghost, danger) and two sizes. A native `<button>`,
 * `type="button"` unless told otherwise, so one in a form never submits by accident.
 */

import type { ButtonHTMLAttributes, Ref } from "react";

import { cx } from "./classes";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";
export type ButtonSize = "sm" | "md";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  ref?: Ref<HTMLButtonElement>;
}

export function Button({ variant = "secondary", size = "md", type = "button", className, ...rest }: ButtonProps) {
  return <button {...rest} type={type} className={cx("hx-btn", "hxp-btn", variant !== "secondary" && `hx-btn-${variant}`, size === "sm" && "hx-btn-sm", className)} />;
}
