import { Badge, Button, Status, Toolbar, Tooltip } from "@kb.ui/react";
import { type CSSProperties, type ReactNode, useId, useState } from "react";
import type { StudioState } from "../state/studioStore";
import { DEFAULT_SCHEME_ID, EMPTY_SCHEME_ID, type SchemeId, schemeToCssVars } from "../ui/schemes";
import { streamStatusLabel } from "./ActivityStrip";

export interface WorkbenchShellProps {
  readonly state: StudioState;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly onOpenProject?: () => void;
  /** Toolbar control that exports the open project. */
  readonly exportPatch?: ReactNode;
  /** Extra toolbar control for connecting outside clients. */
  readonly connect?: ReactNode;
  /** Toolbar toggle for following agent.focus events. */
  readonly followAgentControl?: ReactNode;
  readonly schemeId?: SchemeId;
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
  exportPatch,
  connect,
  followAgentControl,
  schemeId,
  explorer,
  workspace,
  emulator,
  activity,
}: WorkbenchShellProps) {
  const [activityOpen, setActivityOpen] = useState(false);
  const activityTrayId = useId();
  const ready = state.connection.status === "ready" ? state.connection : null;
  const activeScheme: SchemeId = schemeId ?? (ready ? DEFAULT_SCHEME_ID : EMPTY_SCHEME_ID);
  const profileLabel = ready?.profileId ? `Layer 2 · ${ready.profileId}` : "Layer 1 · Generic";
  const isResyncing =
    state.connection.status === "loading" ||
    (state.connection.status === "ready" && state.connection.resyncing);
  const activityStatus = streamStatusLabel(state);

  const schemeVars: CSSProperties = schemeToCssVars(activeScheme);

  return (
    <div
      className="wb-shell crt-voice-reads"
      data-theme="dark"
      data-kb-surface="flat"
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
          {exportPatch}
          <Button variant="secondary" size="sm" onClick={onOpenPalette}>
            <span>Jump to Entity</span>
            <kbd className="wb-kbd crt-voice-counts">⌘K</kbd>
          </Button>
          {connect}
          {followAgentControl}
          <Tooltip content="Resync workspace">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Resync workspace"
              loading={isResyncing}
              onClick={onReconnect}
            >
              <svg
                width="16"
                height="16"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M13.5 8a5.5 5.5 0 1 1-1.35-3.6" />
                <path d="M13.5 2.5v2.75h-2.75" />
              </svg>
            </Button>
          </Tooltip>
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

        <aside className="wb-pane" aria-label="Emulator">
          <div className="wb-emulator-well" data-kb-surface="recessed">
            {emulator}
          </div>
        </aside>
      </div>

      <section className="wb-activity-tray" aria-label="Activity tray">
        <div className="wb-activity-tray-bar">
          <Button
            variant="ghost"
            size="sm"
            className="wb-tray-toggle crt-voice-names"
            aria-expanded={activityOpen}
            aria-controls={activityTrayId}
            onClick={() => setActivityOpen((open) => !open)}
          >
            <svg
              width="12"
              height="12"
              viewBox="0 0 12 12"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              className="wb-tray-chevron"
              data-open={activityOpen ? "true" : "false"}
              aria-hidden="true"
            >
              <path d="M3 7.5 6 4.5l3 3" />
            </svg>
            <span>Activity</span>
            <span className="wb-tray-count crt-voice-counts">({state.activity.length})</span>
          </Button>
          <Status tone={activityStatus.tone} appearance="chip" compact live>
            {activityStatus.text} · seq {state.lastSeq}
          </Status>
        </div>
        <div id={activityTrayId} className="wb-activity-tray-body" hidden={!activityOpen}>
          {activityOpen ? activity : null}
        </div>
      </section>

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
