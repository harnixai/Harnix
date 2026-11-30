/** The copy button of a code block (`markdown`'s `copyLabel`): one click handler for a whole flow, not one per block. */

import { t } from "../i18n/index";

const FLASH_MS = 1200;

/** Copy the code of the block a click landed on; false when the click was not on a copy button. */
export function copyFromCode(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const button = target.closest<HTMLElement>("[data-copy]");
  if (!button) return false;
  const code = button.closest(".hx-code")?.querySelector("code");
  const clip = typeof navigator !== "undefined" ? navigator.clipboard : undefined;
  if (code && clip) {
    clip.writeText(code.textContent ?? "").then(
      () => {
        button.setAttribute("data-done", "");
        setTimeout(() => button.removeAttribute("data-done"), FLASH_MS);
      },
      () => undefined,
    );
  }
  return true;
}

/** What `markdown` takes to draw a code block with its copy button, in the page's language. */
export function codeLabels(): { copyLabel: string; copiedLabel: string } {
  return { copyLabel: t("chat.copyCode"), copiedLabel: t("chat.copied") };
}
