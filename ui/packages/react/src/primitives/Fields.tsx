/**
 * The form controls: Input, Textarea and Select. Each is the native element with the one look every
 * package shares, so what a reader and the keyboard know about a native control still holds; they
 * take every attribute of it. `invalid` sets `aria-invalid`, `mono` is for values read as code.
 */

import type { InputHTMLAttributes, Ref, SelectHTMLAttributes, TextareaHTMLAttributes } from "react";

import { cx } from "./classes";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
  mono?: boolean;
  ref?: Ref<HTMLInputElement>;
}

export function Input({ invalid, mono, className, ...rest }: InputProps) {
  return <input {...rest} aria-invalid={invalid || rest["aria-invalid"]} className={cx("hx-input", mono && "hx-mono", className)} />;
}

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
  mono?: boolean;
  ref?: Ref<HTMLTextAreaElement>;
}

export function Textarea({ invalid, mono, className, ...rest }: TextareaProps) {
  return <textarea {...rest} aria-invalid={invalid || rest["aria-invalid"]} className={cx("hx-input hx-textarea", mono && "hx-mono", className)} />;
}

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  invalid?: boolean;
  ref?: Ref<HTMLSelectElement>;
}

/** A native `<select>` (its options are the caller's `<option>`s), drawn with the shared look. */
export function Select({ invalid, className, ...rest }: SelectProps) {
  return <select {...rest} aria-invalid={invalid || rest["aria-invalid"]} className={cx("hx-input hx-select", className)} />;
}
