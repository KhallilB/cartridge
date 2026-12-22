import { Button, Menu, Status, Toolbar } from "@kb.ui/react";
import { type CSSProperties, type ReactNode, useId, useState } from "react";
import type { ExportPatchAction } from "../project/ExportPatchButton";
import type { StudioState } from "../state/studioStore";
import { ActionTooltip } from "../ui/ActionTooltip";
import { useMotionPreference } from "../ui/motionPreference";
import { DEFAULT_SCHEME_ID, EMPTY_SCHEME_ID, type SchemeId, schemeToCssVars } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import { streamStatusLabel } from "./ActivityStrip";
import { StatusBar } from "./StatusBar";

export interface WorkbenchShellProps {
  readonly state: StudioState;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly onOpenProject?: () => void;
  /** Project-menu action that exports the open project. */
  readonly exportPatchAction?: ExportPatchAction;
  /** Opens the MCP connection dialog from the Project menu. */
  readonly onOpenMcp?: () => void;
  /** Toolbar toggle for following agent.focus events. */
  readonly followAgentControl?: ReactNode;
  readonly explorerOpen?: boolean;
  readonly onToggleExplorer?: () => void;
  readonly emulatorOpen?: boolean;
  readonly onToggleEmulator?: () => void;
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
  exportPatchAction,
  onOpenMcp,
  followAgentControl,
  explorerOpen = true,
  onToggleExplorer,
  emulatorOpen = true,
  onToggleEmulator,
  schemeId,
  explorer,
  workspace,
  emulator,
  activity,
}: WorkbenchShellProps) {
  const [activityOpen, setActivityOpen] = useState(false);
  const activityTrayId = useId();
  const exportReasonId = useId();
  const ready = state.connection.status === "ready" ? state.connection : null;
  const activeScheme: SchemeId = schemeId ?? (ready ? DEFAULT_SCHEME_ID : EMPTY_SCHEME_ID);
  const motion = useMotionPreference();
  const isResyncing =
    state.connection.status === "loading" ||
    (state.connection.status === "ready" && state.connection.resyncing);
  const activityStatus = streamStatusLabel(state);

  const projectLabel = ready
    ? `${ready.project.project.title} · ${formatVersionLabel(ready.project.project.head_rev)}`
    : state.connection.status;
  const schemeVars: CSSProperties = schemeToCssVars(activeScheme);

  return (
    <div
      className="wb-shell crt-voice-reads"
      data-theme="dark"
      data-motion={motion.reduced ? "reduced" : "auto"}
      data-kb-surface="flat"
      data-scheme={activeScheme}
      data-explorer-open={explorerOpen ? "true" : "false"}
      data-emulator-open={emulatorOpen ? "true" : "false"}
      style={schemeVars}
    >
      <header className="wb-topbar">
        <div className="wb-brand crt-voice-names">
          <span>Cartridge</span>
          <Menu>
            <Menu.Trigger
              render={
                <Button
                  variant="ghost"
                  size="sm"
                  className="wb-project-trigger crt-voice-counts"
                  aria-label={`Project menu: ${projectLabel}`}
                />
              }
            >
              <span>{projectLabel}</span>
              <svg
                width="12"
                height="12"
                viewBox="0 0 12 12"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M3 4.5 6 7.5l3-3" />
              </svg>
            </Menu.Trigger>
            <Menu.Content align="start" side="bottom" className="wb-project-menu crt-voice-reads">
              {onOpenProject && (
                <Menu.Item onClick={onOpenProject}>Open / Switch Project…</Menu.Item>
              )}
              {exportPatchAction && (
                <>
                  <ActionTooltip label="Export patch" detail={exportPatchAction.reason}>
                    <Menu.Item
                      disabled={exportPatchAction.disabled || exportPatchAction.busy}
                      aria-describedby={exportPatchAction.reason ? exportReasonId : undefined}
                      aria-busy={exportPatchAction.busy || undefined}
                      onClick={exportPatchAction.onExport}
                    >
                      {exportPatchAction.busy ? "Exporting patch…" : "Export patch…"}
                    </Menu.Item>
                  </ActionTooltip>
                  {exportPatchAction.reason && (
                    <span id={exportReasonId} className="crt-sr-only">
                      {exportPatchAction.reason}
                    </span>
                  )}
                </>
              )}
              {onOpenMcp && <Menu.Item onClick={onOpenMcp}>Connect MCP…</Menu.Item>}
              <Menu.Separator />
              <Menu.Item disabled={isResyncing} onClick={onReconnect}>
                Resync workspace
              </Menu.Item>
            </Menu.Content>
          </Menu>
        </div>

        <Toolbar appearance="flat" aria-label="Workbench actions" className="wb-actions">
          {onToggleExplorer && (
            <ActionTooltip label={explorerOpen ? "Hide explorer" : "Show explorer"} shortcut="⌘B">
              <Button
                variant={explorerOpen ? "ghost" : "secondary"}
                size="icon"
                aria-label="Toggle explorer"
                aria-pressed={explorerOpen}
                onClick={onToggleExplorer}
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
                  <rect x="2" y="2.5" width="12" height="11" rx="2" />
                  <path d="M6 2.5v11" />
                </svg>
              </Button>
            </ActionTooltip>
          )}
          {onToggleEmulator && (
            <ActionTooltip label={emulatorOpen ? "Hide emulator" : "Show emulator"} shortcut="⌘E">
              <Button
                variant={emulatorOpen ? "ghost" : "secondary"}
                size="icon"
                aria-label="Toggle emulator"
                aria-pressed={emulatorOpen}
                onClick={onToggleEmulator}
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
                  <rect x="2" y="2.5" width="12" height="11" rx="2" />
                  <path d="M10 2.5v11" />
                </svg>
              </Button>
            </ActionTooltip>
          )}
          <ActionTooltip label="Resync workspace">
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
          </ActionTooltip>
          {followAgentControl}
          <ActionTooltip label="Jump to entity" shortcut="⌘K">
            <Button
              variant="secondary"
              size="sm"
              className="wb-jump-trigger"
              onClick={onOpenPalette}
            >
              <svg
                width="14"
                height="14"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <circle cx="7" cy="7" r="4.5" />
                <path d="m10.5 10.5 3 3" />
              </svg>
              <span>Jump to Entity</span>
              <kbd className="wb-kbd crt-voice-counts">⌘K</kbd>
            </Button>
          </ActionTooltip>
        </Toolbar>
      </header>

      <div className="wb-panes">
        <nav className="wb-pane wb-pane-explorer" aria-label="Explorer">
          <div className="wb-pane-header crt-voice-names">
            <span>Explorer</span>
            <span className="crt-voice-counts">
              {ready ? `${ready.schemas.length} schemas` : "—"}
            </span>
          </div>
          <div className="wb-pane-body">{explorer}</div>
        </nav>

        <main className="wb-pane wb-pane-main" aria-label="Workspace">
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

        <aside className="wb-pane wb-pane-emulator" aria-label="Emulator">
          <div className="wb-emulator-well" data-kb-surface="recessed">
            {emulator}
          </div>
        </aside>
      </div>

      <section className="wb-activity-tray" aria-label="Activity tray">
        <div className="wb-activity-tray-bar">
          <ActionTooltip label={activityOpen ? "Hide activity" : "Show activity"}>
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
          </ActionTooltip>
          <Status tone={activityStatus.tone} appearance="chip" compact live>
            {activityStatus.text} · seq {state.lastSeq}
          </Status>
        </div>
        <div id={activityTrayId} className="wb-activity-tray-body" hidden={!activityOpen}>
          {activityOpen ? activity : null}
        </div>
      </section>

      <StatusBar
        profileId={ready?.profileId}
        capabilities={ready?.project.capabilities}
        motion={motion}
      />
    </div>
  );
}
