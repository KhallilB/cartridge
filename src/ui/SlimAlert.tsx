import type { ReactNode } from "react";
import "./slimAlert.css";

const SIGNS = { danger: "✕", warning: "!", success: "✓", info: "i" } as const;

export interface SlimAlertProps {
  readonly tone: keyof typeof SIGNS;
  readonly title: string;
  /** Set to "alert" when a press just failed, whatever its tone. */
  readonly role?: "alert" | "status";
  /** Inside a live region, which already reads it out. */
  readonly isQuiet?: boolean;
  readonly children?: ReactNode;
  readonly actions?: ReactNode;
}

/** One outlined row for a status: icon, words and at most one action. Never a filled block. */
export function SlimAlert(props: SlimAlertProps) {
  const { tone, title, children, actions } = props;
  const { role = tone === "danger" ? "alert" : "status" } = props;
  return (
    <div
      role={props.isQuiet ? undefined : role}
      className="crt-slim-alert crt-arrive crt-voice-reads"
      data-tone={tone}
    >
      <span className="crt-slim-alert-sign" aria-hidden="true">
        {SIGNS[tone]}
      </span>
      <p>
        <strong>{title}</strong>
        {children && <span> {children}</span>}
      </p>
      {actions}
    </div>
  );
}
