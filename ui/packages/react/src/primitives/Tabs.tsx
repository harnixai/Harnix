/**
 * A tab strip: `tablist` of `tab`s, ←/→ (Home/End) move between them and choose, the chosen one is
 * the only tab stop. Every tab has the one look; a `pinned` one (it stands in every strip, and is not
 * closed) differs only by a pin icon. `panelId` names the panel the chosen tab controls
 * (`aria-controls`); render it with `role="tabpanel"` and `aria-labelledby={tabId(base, id)}`.
 */

import { useId, type KeyboardEvent, type ReactNode } from "react";

import { Glyph } from "../glyph";
import { useT } from "../i18n/index";
import { cx, dataAttrs } from "./classes";
import { moveAmong } from "./roving";

export interface TabItem {
  id: string;
  label: ReactNode;
  pinned?: boolean;
  disabled?: boolean;
  /** A small figure after the label (a count). */
  badge?: ReactNode;
  testId?: string;
  /** Extra `data-*` attributes (the key without the prefix). */
  data?: Record<string, string>;
}

export interface TabsProps {
  tabs: TabItem[];
  value: string;
  onChange: (id: string) => void;
  label: string;
  /** The id of the panel the chosen tab controls. */
  panelId?: string;
  /** The prefix of the tabs' DOM ids (default: generated); see `tabId`. */
  idBase?: string;
  className?: string;
  testId?: string;
}

/** The DOM id of the tab `id` in a strip with `idBase`. */
export function tabId(idBase: string, id: string): string {
  return `${idBase}-tab-${id}`;
}

export function Tabs({ tabs, value, onChange, label, panelId, idBase, className, testId }: TabsProps) {
  const t = useT();
  const generated = useId();
  const base = idBase ?? generated;
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const to = moveAmong(event, '[role="tab"]', true);
    const enabled = tabs.filter((tab) => !tab.disabled);
    if (to >= 0 && enabled[to]) onChange(enabled[to]!.id);
  };
  const chosen = tabs.some((tab) => tab.id === value && !tab.disabled);
  return (
    <div role="tablist" aria-label={label} className={cx("hx-tabs", className)} data-testid={testId} onKeyDown={keys}>
      {tabs.map((tab, i) => {
        const on = tab.id === value;
        return (
          <button
            key={tab.id}
            type="button"
            role="tab"
            id={tabId(base, tab.id)}
            aria-selected={on}
            aria-controls={on ? panelId : undefined}
            disabled={tab.disabled}
            tabIndex={on || (!chosen && i === 0) ? 0 : -1}
            className={cx("hx-tab", on && "on", tab.pinned && "pinned")}
            data-pinned={tab.pinned ? "true" : undefined}
            data-testid={tab.testId}
            {...dataAttrs(tab.data)}
            onClick={() => onChange(tab.id)}
          >
            {tab.pinned ? (
              <span className="hx-tab-pin" title={t("primitives.pinned")}>
                <Glyph name="pin" className="hx-tab-pin-glyph" />
                <span className="hx-sr-only">{t("primitives.pinned")}</span>
              </span>
            ) : null}
            {tab.label}
            {tab.badge != null ? <span className="hx-tab-badge">{tab.badge}</span> : null}
          </button>
        );
      })}
    </div>
  );
}
