/**
 * The second question before something that cannot be taken back: a modal `alertdialog` over the
 * page (a layer, so Escape cancels it, Tab stays in it, the page under it is inert). The focus
 * opens on Cancel, not on the dangerous button; with `acknowledge` the button stays off until the
 * person has ticked that they understand.
 */

import { useId, useRef, useState, type ReactNode } from "react";

import { useLayer } from "../layers";
import { useT } from "../i18n/index";
import { Button } from "./Button";

export interface RiskConfirmProps {
  title: string;
  children: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  /** Ask for a tick (this text) before the dangerous button works. */
  acknowledge?: string;
  /** Running: both buttons wait. */
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  testId?: string;
}

export function RiskConfirm({ title, children, confirmLabel, cancelLabel, acknowledge, busy, onConfirm, onCancel, testId }: RiskConfirmProps) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [ack, setAck] = useState(false);
  const titleId = useId();
  const bodyId = useId();
  const layer = useLayer(box, { modal: true, close: onCancel, initial: () => cancel.current });
  return (
    <div className="hx-risk-veil" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div
        ref={box}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={bodyId}
        tabIndex={-1}
        className="hx-risk"
        data-testid={testId}
        onKeyDown={layer.onKeyDown}
      >
        <h2 id={titleId} className="hx-risk-title">
          {title}
        </h2>
        <div id={bodyId} className="hx-risk-body">
          {children}
        </div>
        {acknowledge ? (
          <label className="hx-risk-ack">
            <input type="checkbox" checked={ack} onChange={(e) => setAck(e.target.checked)} data-testid="risk-ack" />
            {acknowledge}
          </label>
        ) : null}
        <div className="hx-risk-foot">
          <Button ref={cancel} variant="ghost" disabled={busy} onClick={onCancel} data-testid="risk-cancel">
            {cancelLabel ?? t("common.cancel")}
          </Button>
          <Button variant="danger" disabled={busy || (acknowledge != null && !ack)} onClick={onConfirm} data-testid="risk-confirm">
            {confirmLabel ?? t("common.confirm")}
          </Button>
        </div>
      </div>
    </div>
  );
}
