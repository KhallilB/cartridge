import { Badge, Button, Toolbar } from "@kb.ui/react";
import { type CSSProperties, type ReactNode, useState } from "react";
import type { StudioState } from "../state/studioStore";
import {
  type StorageLike,
  type UiDensity,
  readUiDensity,
  toggleUiDensity,
  writeUiDensity,
} from "../ui/density";
import { DEFAULT_SCHEME_ID, EMPTY_SCHEME_ID, type SchemeId, schemeToCssVars } from "../ui/schemes";

export interface WorkbenchShellProps {
  readonly state: StudioState;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly onOpenProject?: () => void;
  /** Extra toolbar control for connecting outside clients. */
  readonly connect?: ReactNode;
  readonly schemeId?: SchemeId;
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
  onOpenProject,
  connect,
  schemeId,
  densityStorage,
  explorer,
  workspace,
  emulator,
  activity,
}: WorkbenchShellProps) {
  const [density, setDensity] = useState<UiDensity>(() => readUiDensity(densityStorage));
  const ready = state.connection.status === "ready" ? state.connection : null;
  const activeScheme: SchemeId = schemeId ?? (ready ? DEFAULT_SCHEME_ID : EMPTY_SCHEME_ID);
  const profileLabel = ready?.profileId ? `Layer 2 · ${ready.profileId}` : "Layer 1 · Generic";

  const handleToggleDensity = () => {
    setDensity((prev) => {
      const next = toggleUiDensity(prev);
      writeUiDensity(next, densityStorage);
      return next;
    });
  };

  const schemeVars: CSSProperties = schemeToCssVars(activeScheme);

  return (
    <div
      className="wb-shell crt-voice-reads"
      data-theme="dark"
      data-kb-surface="flat"
      data-density={density}
      data-scheme={activeScheme}
      style={schemeVars}
    >
      <header className="wb-topbar">
        <div className="wb-brand crt-voice-names">
          <span>Cartridge</span>
          <Badge tone="info" appearance="chip" mono preserveCase>
            {ready
              ? `${ready.project.project.title} · r${ready.project.project.head_rev}`
              : state.connection.status}
          </Badge>
        </div>
        <Toolbar appearance="flat" aria-label="Workbench actions" className="wb-actions">
          {onOpenProject && (
            <Button variant="secondary" size="sm" onClick={onOpenProject}>
              Open…
            </Button>
          )}
          <Button variant="secondary" size="sm" onClick={onOpenPalette}>
            <span>Jump to Entity</span>
            <kbd className="wb-kbd crt-voice-counts">⌘K</kbd>
          </Button>
          <Button
            variant="ghost"
            size="sm"
            aria-pressed={density === "compact"}
            aria-label={`Density: ${density}`}
            onClick={handleToggleDensity}
          >
            {density === "compact" ? "Compact" : "Comfortable"}
          </Button>
          {connect}
          <Button variant="ghost" size="sm" onClick={onReconnect}>
            Resync
          </Button>
        </Toolbar>
      </header>

      <div className="wb-panes">
        <nav className="wb-pane" aria-label="Explorer">
          <div className="wb-pane-header crt-voice-names">
            <span>Explorer</span>
            <span className="crt-voice-counts">
              {ready ? `${ready.schemas.length} schemas` : "—"}
            </span>
          </div>
          <div className="wb-pane-body">{explorer}</div>
        </nav>

        <main className="wb-pane" aria-label="Workspace">
          <div className="wb-pane-header crt-voice-names">
            <span>Inspector / Map</span>
            <span className="crt-voice-counts">
              {state.selection
                ? `${state.selection.schemaId}#${state.selection.entityId}`
                : "No selection"}
            </span>
          </div>
          <div className="wb-pane-body">{workspace}</div>
        </main>

        <aside className="wb-pane" aria-label="Emulator and Activity">
          <div className="wb-right-split">
            <section className="wb-emulator-well" data-kb-surface="recessed" aria-label="Emulator">
              {emulator}
            </section>
            {activity}
          </div>
        </aside>
      </div>

      <footer
        className="wb-statusbar crt-voice-counts"
        aria-label="Capabilities and profile status"
      >
        <span>{profileLabel}</span>
        <div className="wb-cap-list">
          {ready?.project.capabilities.map((cap) => (
            <Badge
              key={cap.kind}
              title={cap.reason ?? undefined}
              tone={cap.available ? "success" : "warning"}
              appearance="chip"
              mono
              preserveCase
            >
              {cap.available ? "ON" : "OFF"} {cap.kind}
            </Badge>
          ))}
        </div>
      </footer>
    </div>
  );
}
