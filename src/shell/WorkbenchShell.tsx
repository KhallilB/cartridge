import { type ReactNode, useState } from "react";
import type { StudioState } from "../state/studioStore";
import {
  type StorageLike,
  type UiDensity,
  loadUiDensity,
  saveUiDensity,
  toggleUiDensity,
} from "../ui/density";
import { Badge, Button, KbdHint, PanelHeader, Toolbar } from "../ui/primitives";

export interface WorkbenchShellProps {
  readonly state: StudioState;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly densityStorage?: StorageLike | null;
  readonly explorer?: ReactNode;
  readonly workspace?: ReactNode;
  readonly emulator?: ReactNode;
  readonly activity?: ReactNode;
}

export function WorkbenchShell({
  state,
  onOpenPalette,
  onReconnect,
  densityStorage,
  explorer,
  workspace,
  emulator,
  activity,
}: WorkbenchShellProps) {
  const [density, setDensity] = useState<UiDensity>(() => loadUiDensity(densityStorage));
  const ready = state.connection.status === "ready" ? state.connection : null;
  const profileLabel = ready?.profileId ? `Layer 2 · ${ready.profileId}` : "Layer 1 · Generic";
  const isCompact = density === "compact";
  const densityLabel = isCompact ? "Compact" : "Comfortable";

  const handleToggleDensity = () => {
    const next = toggleUiDensity(density);
    setDensity(next);
    saveUiDensity(next, densityStorage);
  };

  return (
    <div className="wb-shell" data-density={density}>
      <header className="wb-topbar">
        <div className="wb-brand">
          <span>Cartridge</span>
          <span className="wb-brand-tag">
            {ready
              ? `${ready.project.project.title} · r${ready.project.project.head_rev}`
              : state.connection.status}
          </span>
        </div>
        <Toolbar aria-label="Workbench actions">
          <Button size="sm" onClick={onOpenPalette}>
            <span>Jump to Entity</span>
            <KbdHint>⌘K</KbdHint>
          </Button>
          <Button
            size="sm"
            aria-pressed={isCompact}
            aria-label={`Density: ${densityLabel}`}
            onClick={handleToggleDensity}
          >
            <span>{densityLabel}</span>
          </Button>
          <Button size="sm" onClick={onReconnect}>
            Resync
          </Button>
        </Toolbar>
      </header>

      <div className="wb-panes">
        <nav className="wb-pane" aria-label="Explorer">
          <PanelHeader
            title="Explorer"
            trailing={ready ? `${ready.schemas.length} schemas` : "—"}
          />
          <div className="wb-pane-body">{explorer}</div>
        </nav>

        <main className="wb-pane" aria-label="Workspace">
          <PanelHeader
            title="Inspector / Map"
            trailing={
              state.selection
                ? `${state.selection.schemaId}#${state.selection.entityId}`
                : "No selection"
            }
          />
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
            <Badge
              key={cap.kind}
              tone={cap.available ? "ok" : "warn"}
              title={cap.reason ?? undefined}
            >
              {cap.available ? "ON" : "OFF"} {cap.kind}
            </Badge>
          ))}
        </div>
      </footer>
    </div>
  );
}
