import { Button } from "@kb.ui/react";
import type { CSSProperties } from "react";
import { agentLabel } from "../chat/agents";
import type { AgentStatus } from "../ipc/types";
import { ActionTooltip } from "../ui/ActionTooltip";
import { Icon } from "./icons";
import { TOOL_IDS, type ToolId } from "./layout";
import { DRAWER_ID, type WorkspaceLayout, railButtonId } from "./useWorkspaceLayout";

export const TOOL_LABELS: Readonly<Record<ToolId, string>> = {
  entities: "Records",
  map: "Map",
  bytes: "Bytes",
  changes: "Changes",
  checkpoints: "Checkpoints",
};

export interface RailAgent {
  /** Null until the saved settings have been read. */
  readonly status: AgentStatus | null;
  readonly onOpen: () => void;
}

export interface ActivityRailProps {
  readonly layout: WorkspaceLayout;
  /** False until a game is open; the tools have nothing to show before then. */
  readonly ready: boolean;
  readonly pendingCount: number;
  readonly atLibrary: boolean;
  readonly onLibrary?: () => void;
  readonly agent?: RailAgent;
}

const describeAgent = (status: AgentStatus | null) =>
  status === null
    ? "Checking the agent"
    : status.configured
      ? `${agentLabel(status) ?? "Agent"} is set up`
      : "No agent set up";

export function ActivityRail({
  layout,
  ready,
  pendingCount,
  atLibrary,
  onLibrary,
  agent,
}: ActivityRailProps) {
  return (
    <nav className="ws-rail" aria-label="Tools">
      <span
        className="ws-rail-marker"
        data-open={layout.drawerOpen}
        style={{ "--ws-tool-index": TOOL_IDS.indexOf(layout.tool) } as CSSProperties}
        aria-hidden="true"
      />
      {TOOL_IDS.map((tool) => {
        const active = layout.drawerOpen && layout.tool === tool;
        const badge = tool === "changes" && pendingCount > 0;
        const label = TOOL_LABELS[tool];
        return (
          <ActionTooltip
            key={tool}
            side="right"
            label={label}
            shortcut={tool === layout.tool ? "⌘B" : undefined}
            detail={badge ? `${pendingCount} waiting for you` : undefined}
          >
            <Button
              id={railButtonId(tool)}
              variant="ghost"
              size="icon"
              className="ws-rail-btn"
              aria-label={label}
              aria-expanded={active}
              aria-controls={DRAWER_ID}
              disabled={!ready}
              focusableWhenDisabled
              onClick={() => layout.toggleTool(tool)}
            >
              <Icon name={tool} size={18} />
              {badge && <span className="ws-rail-badge" aria-hidden="true" />}
            </Button>
          </ActionTooltip>
        );
      })}
      <span className="ws-rail-gap" />
      {onLibrary && (
        <ActionTooltip side="right" label="Library">
          <Button
            variant="ghost"
            size="icon"
            className="ws-rail-btn"
            aria-label="Library"
            aria-pressed={atLibrary}
            onClick={onLibrary}
          >
            <Icon name="library" size={18} />
          </Button>
        </ActionTooltip>
      )}
      {agent && (
        <ActionTooltip side="right" label="Agent settings" detail={describeAgent(agent.status)}>
          <Button
            variant="ghost"
            size="icon"
            className="ws-rail-btn"
            aria-label="Agent settings"
            aria-description={describeAgent(agent.status)}
            onClick={agent.onOpen}
          >
            <Icon name="agent" size={18} />
            <span
              className="ws-agent-dot"
              data-ready={agent.status?.configured ? "true" : "false"}
              aria-hidden="true"
            />
          </Button>
        </ActionTooltip>
      )}
    </nav>
  );
}
