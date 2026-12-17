import type { ReactNode } from "react";
import type { StudioState } from "../state/studioStore";

export interface WorkbenchShellProps {
  readonly state: StudioState;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly explorer?: ReactNode;
  readonly workspace?: ReactNode;
  readonly emulator?: ReactNode;
  readonly activity?: ReactNode;
}

export function WorkbenchShell({
  state,
  onOpenPalette,
  onReconnect,
  explorer,
  workspace,
  emulator,
  activity,
}: WorkbenchShellProps) {
  const ready = state.connection.status === "ready" ? state.connection : null;
  const profileLabel = ready?.profileId ? `Layer 2 · ${ready.profileId}` : "Layer 1 · Generic";

  return (
    <div className="wb-shell">
      <header className="wb-topbar">
        <div className="wb-brand">
          <span>Cartridge</span>
          <span className="wb-brand-tag">
            {ready
              ? `${ready.project.project.title} · r${ready.project.project.head_rev}`
              : state.connection.status}
          </span>
        </div>
        <div className="wb-actions">
          <button type="button" className="wb-btn" onClick={onOpenPalette}>
            <span>Jump to Entity</span>
            <kbd className="wb-kbd">⌘K</kbd>
          </button>
          <button type="button" className="wb-btn" onClick={onReconnect}>
            Resync
          </button>
        </div>
      </header>

      <div className="wb-panes">
        <nav className="wb-pane" aria-label="Explorer">
          <div className="wb-pane-header">
            <span>Explorer</span>
            <span>{ready ? `${ready.schemas.length} schemas` : "—"}</span>
          </div>
          <div className="wb-pane-body">{explorer}</div>
        </nav>

        <main className="wb-pane" aria-label="Workspace">
          <div className="wb-pane-header">
            <span>Inspector / Map</span>
            <span>
              {state.selection
                ? `${state.selection.schemaId}#${state.selection.entityId}`
                : "No selection"}
            </span>
          </div>
          <div className="wb-pane-body">{workspace}</div>
        </main>

        <aside className="wb-pane" aria-label="Emulator and Activity">
          <div className="wb-right-split">
            <section className="wb-emulator-well" aria-label="Emulator">
              {emulator}
            </section>
            {activity}
          </div>
        </aside>
      </div>

      <footer className="wb-statusbar" aria-label="Capabilities and profile status">
        <span>{profileLabel}</span>
        <div className="wb-cap-list">
          {ready?.project.capabilities.map((cap) => (
            <span
              key={cap.kind}
              title={cap.reason ?? undefined}
              className={`wb-badge ${cap.available ? "wb-badge--ok" : "wb-badge--warn"}`}
            >
              {cap.available ? "ON" : "OFF"} {cap.kind}
            </span>
          ))}
        </div>
      </footer>
    </div>
  );
}
