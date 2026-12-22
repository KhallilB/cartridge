import { OVERLAY_BUTTONS } from "./model";

export interface AgentInputOverlayProps {
  readonly keys: number;
}

export function AgentInputOverlay({ keys }: AgentInputOverlayProps) {
  return (
    <output
      className="emu-agent-overlay"
      data-testid="agent-input-overlay"
      aria-live="polite"
      aria-label="Agent controller input"
    >
      {OVERLAY_BUTTONS.map(({ label, bit }) => {
        const active = (keys & bit) !== 0;
        return (
          <span
            key={label}
            className="emu-agent-key crt-voice-counts"
            data-button={label}
            data-active={active ? "true" : "false"}
            aria-pressed={active}
          >
            {label}
          </span>
        );
      })}
    </output>
  );
}
