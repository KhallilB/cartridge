import { Button } from "@kb.ui/react";
import type { ReactNode } from "react";
import "./slimAlert.css";

export type SlimAlertTone = "danger" | "warning" | "success" | "info";

export interface SlimAlertProps {
  readonly tone: SlimAlertTone;
  readonly title: string;
  readonly children?: ReactNode;
  readonly actions?: ReactNode;
  readonly onDismiss?: () => void;
  readonly role?: "alert" | "status";
}

const ICONS: Readonly<Record<SlimAlertTone, string>> = {
  danger: "!",
  warning: "!",
  success: "✓",
  info: "i",
};

/** Compact single-row outlined status bar per docs/design-language.md rule 9. */
export function SlimAlert({
  tone,
  title,
  children,
  actions,
  onDismiss,
  role = tone === "danger" ? "alert" : "status",
}: SlimAlertProps) {
  return (
    <div className="crt-slim-alert crt-voice-reads" data-tone={tone} role={role}>
      <span className="crt-slim-alert-icon" aria-hidden="true">
        {ICONS[tone]}
      </span>
      <div className="crt-slim-alert-body">
        <span className="crt-slim-alert-title">{title}</span>
        {children && <span className="crt-slim-alert-msg">{children}</span>}
      </div>
      {(actions || onDismiss) && (
        <div className="crt-slim-alert-actions">
          {actions}
          {onDismiss && (
            <Button variant="ghost" size="icon" aria-label="Dismiss" onClick={onDismiss}>
              ×
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
