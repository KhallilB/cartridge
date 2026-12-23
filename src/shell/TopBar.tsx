import { Button, Menu, Toolbar } from "@kb.ui/react";
import { useId } from "react";
import type { ExportPatchAction } from "../project/ExportPatchButton";
import type { StudioState } from "../state/studioStore";
import { ActionTooltip } from "../ui/ActionTooltip";
import { formatVersionLabel } from "../ui/versionLabel";
import { Icon, Mark } from "./icons";
import { DOCK_ID, DOCK_TOGGLE_ID, DRAWER_ID, type WorkspaceLayout } from "./useWorkspaceLayout";

export interface TopBarProps {
  readonly state: StudioState;
  readonly layout: WorkspaceLayout;
  readonly onOpenPalette: () => void;
  readonly onReconnect: () => void;
  readonly onOpenProject?: () => void;
  readonly onLibrary?: () => void;
  readonly onAgents?: () => void;
  readonly exportPatchAction?: ExportPatchAction;
  readonly onFollowAgent?: () => void;
}

function heading({ connection }: StudioState): string {
  if (connection.status === "ready") {
    const { title, head_rev } = connection.project.project;
    return `${title} · ${formatVersionLabel(head_rev)}`;
  }
  if (connection.status === "loading") return "Opening…";
  return connection.status === "error" ? "Couldn't open this project" : "No project open";
}

export function TopBar(props: TopBarProps) {
  const { state, layout, exportPatchAction: patch } = props;
  const patchReasonId = useId();
  const ready = state.connection.status === "ready";
  const resyncing =
    state.connection.status === "loading" ||
    (state.connection.status === "ready" && state.connection.resyncing);
  const follow = state.followAgent;

  return (
    <header className="ws-topbar">
      <div className="ws-topbar-start">
        <Mark />
        <Menu>
          <Menu.Trigger
            render={
              <Button variant="ghost" size="sm" aria-label="Project menu" aria-busy={resyncing} />
            }
          >
            <span>Project</span>
            <Icon name="chevron" size={12} />
          </Menu.Trigger>
          <Menu.Content align="start" side="bottom" className="crt-voice-reads" data-theme="dark">
            {props.onOpenProject && (
              <Menu.Item onClick={props.onOpenProject}>Open another game…</Menu.Item>
            )}
            {props.onLibrary && <Menu.Item onClick={props.onLibrary}>Library</Menu.Item>}
            {patch && (
              <>
                <ActionTooltip label="Export patch" detail={patch.reason}>
                  <Menu.Item
                    disabled={patch.disabled || patch.busy}
                    aria-describedby={patch.reason ? patchReasonId : undefined}
                    aria-busy={patch.busy || undefined}
                    onClick={patch.onExport}
                  >
                    {patch.busy ? "Exporting patch…" : "Export patch…"}
                  </Menu.Item>
                </ActionTooltip>
                {patch.reason && (
                  <span id={patchReasonId} className="crt-sr-only">
                    {patch.reason}
                  </span>
                )}
              </>
            )}
            {props.onAgents && <Menu.Item onClick={props.onAgents}>Agent settings…</Menu.Item>}
            <Menu.Separator />
            <Menu.Item disabled={resyncing} onClick={props.onReconnect}>
              Refresh
            </Menu.Item>
          </Menu.Content>
        </Menu>
      </div>

      <h1 className="ws-title crt-voice-names">{heading(state)}</h1>

      <Toolbar appearance="flat" aria-label="Project actions" className="ws-actions">
        <ActionTooltip label="Find record" shortcut="⌘K">
          <Button
            variant="secondary"
            size="sm"
            className="ws-jump"
            aria-label="Find record"
            onClick={props.onOpenPalette}
          >
            <Icon name="search" size={14} />
            <span className="ws-jump-word">Find</span>
            <kbd className="wb-kbd crt-voice-counts">⌘K</kbd>
          </Button>
        </ActionTooltip>
        {props.onFollowAgent && (
          <ActionTooltip
            label={follow ? "Stop following the agent" : "Follow the agent"}
            detail="Opens each record the agent is working on"
          >
            <Button
              variant="ghost"
              size="icon"
              className="ws-toggle"
              aria-label="Follow agent"
              aria-pressed={follow}
              onClick={props.onFollowAgent}
            >
              <Icon name="follow" />
            </Button>
          </ActionTooltip>
        )}
        <ActionTooltip
          label={layout.drawerOpen ? "Hide side panel" : "Show side panel"}
          shortcut="⌘B"
        >
          <Button
            variant="ghost"
            size="icon"
            className="ws-toggle"
            aria-label={layout.drawerOpen ? "Hide side panel" : "Show side panel"}
            aria-expanded={layout.drawerOpen}
            aria-controls={DRAWER_ID}
            disabled={!ready}
            onClick={layout.toggleDrawer}
          >
            <Icon name="drawer" />
          </Button>
        </ActionTooltip>
        <ActionTooltip label={layout.dockOpen ? "Hide emulator" : "Show emulator"} shortcut="⌘E">
          <Button
            id={DOCK_TOGGLE_ID}
            variant="ghost"
            size="icon"
            className="ws-toggle"
            aria-label={layout.dockOpen ? "Hide emulator" : "Show emulator"}
            aria-expanded={layout.dockOpen}
            aria-controls={DOCK_ID}
            disabled={!ready}
            onClick={layout.toggleDock}
          >
            <Icon name="emulator" />
          </Button>
        </ActionTooltip>
      </Toolbar>
    </header>
  );
}
