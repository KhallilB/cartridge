import { Button } from "@kb.ui/react";
import { type Dispatch, type ReactNode, type SetStateAction, useCallback, useState } from "react";
import { CheckpointsPanel } from "../approvals/CheckpointsPanel";
import { RevisionTimeline } from "../approvals/RevisionTimeline";
import { useVersionNames } from "../approvals/useVersionNames";
import { BytesPanel } from "../hex/BytesPanel";
import { ChangesPanel, type Comparison, FIRST_COMPARISON } from "../hex/ChangesPanel";
import { rowStart } from "../hex/hexModel";
import { EntityExplorer, type ExplorerView } from "../inspector/EntityExplorer";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import type { StudioClient } from "../ipc/client";
import type {
  CapabilityDescriptor,
  CapabilityKind,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
import { FIRST_MAP_VIEW, type MapView } from "../map/mapModel";
import type { EntitySelection } from "../state/studioStore";
import { SlimAlert } from "../ui/SlimAlert";
import type { SchemeId } from "../ui/schemes";
import { TOOL_LABELS } from "./ActivityRail";
import type { ToolId } from "./layout";
import "../hex/hex.css";

export interface ToolViews {
  readonly offset: number;
  /** The version Bytes reads; null follows the latest. */
  readonly bytesRev: number | null;
  readonly comparison: Comparison;
  readonly map: MapView;
  readonly explorer: ExplorerView;
}

const FIRST_VIEWS: ToolViews = {
  offset: 0,
  bytesRev: null,
  comparison: FIRST_COMPARISON,
  map: FIRST_MAP_VIEW,
  explorer: { schemaId: null, query: "" },
};

/** Where each tool was left, so a closed panel reopens in place. Another project starts fresh. */
export function useToolViews(projectId: string | undefined) {
  const [held, setHeld] = useState({ projectId, views: FIRST_VIEWS });
  if (held.projectId !== projectId) setHeld({ projectId, views: FIRST_VIEWS });
  const update = useCallback(
    (change: (views: ToolViews) => Partial<ToolViews>) =>
      setHeld((prev) => ({ ...prev, views: { ...prev.views, ...change(prev.views) } })),
    [],
  );
  return [held.projectId === projectId ? held.views : FIRST_VIEWS, update] as const;
}

export interface ToolPanelsProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly romSize: number;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly schemas: readonly EntitySchema[];
  readonly proposals: readonly ProposalSummary[];
  readonly activity: readonly StudioEvent[];
  readonly scheme?: SchemeId;
  readonly tool: ToolId;
  readonly views: ToolViews;
  readonly onViews: (change: (views: ToolViews) => Partial<ToolViews>) => void;
  readonly onOpenTool: (tool: ToolId) => void;
  /** The open record's editor, or null while the list is showing. */
  readonly inspector: ReactNode;
  readonly map: (view: MapView, onViewChange: Dispatch<SetStateAction<MapView>>) => ReactNode;
  readonly onSelectEntity: (selection: EntitySelection | null) => void;
  readonly onCommitted: (rev: number) => void | Promise<void>;
  /** Wraps every commit made here, since a new version resets the open record's draft. */
  readonly onBeforeCommit: (run: () => void) => void;
  readonly onNotify: (notice: InspectorNotice) => void;
}

export function ToolPanels(props: ToolPanelsProps) {
  const { client, projectId, headRev, romSize, capabilities, schemas, proposals, scheme } = props;
  const { tool, views, onViews, onOpenTool, inspector, onSelectEntity } = props;
  const { onCommitted, onBeforeCommit, onNotify } = props;
  const listsVersions = tool === "changes" || tool === "checkpoints";
  const names = useVersionNames(client, projectId, headRev, listsVersions);

  // The map reads its list again whenever this changes.
  const onMapView = useCallback<Dispatch<SetStateAction<MapView>>>(
    (next) => onViews((prev) => ({ map: typeof next === "function" ? next(prev.map) : next })),
    [onViews],
  );

  const gated = (kind: CapabilityKind, panel: () => ReactNode) => {
    const cap = capabilities.find((c) => c.kind === kind);
    if (cap?.available) return panel();
    return (
      <SlimAlert tone="info" title="Not available for this game:">
        {cap?.reason ?? "no reason given"}.
      </SlimAlert>
    );
  };

  const panels: Readonly<Record<Exclude<ToolId, "entities">, () => ReactNode>> = {
    map: () => gated("map_view", () => props.map(views.map, onMapView)),
    bytes: () =>
      gated("hex_inspect", () => (
        <BytesPanel
          client={client}
          projectId={projectId}
          rev={views.bytesRev ?? headRev}
          headRev={headRev}
          onShowLatest={() => {
            onViews(() => ({ bytesRev: null }));
            // The pressed button goes away, so the panel takes its focus.
            onOpenTool("bytes");
          }}
          romSize={romSize}
          offset={views.offset}
          onOffsetChange={(offset) => onViews(() => ({ offset }))}
        />
      )),
    changes: () => (
      <>
        {headRev > 0 && (
          <RevisionTimeline
            projectId={projectId}
            headRev={headRev}
            client={client}
            names={names}
            scheme={scheme}
            onCompareRevision={(fromRev) =>
              onViews(() => ({
                comparison: { fromRev, pinnedTo: null, pages: [0], pagedTo: headRev },
              }))
            }
            onCommitted={onCommitted}
            onBeforeRestore={onBeforeCommit}
            onNotify={onNotify}
          />
        )}
        {gated("byte_diff", () => (
          <ChangesPanel
            client={client}
            projectId={projectId}
            headRev={headRev}
            names={names}
            comparison={views.comparison}
            onCompare={(comparison) => onViews(() => ({ comparison }))}
            onShowBytes={(target) => {
              onViews(() => ({ offset: rowStart(target), bytesRev: null }));
              onOpenTool("bytes");
            }}
            schemas={schemas}
            proposals={proposals}
            onOpenEntity={onSelectEntity}
          />
        ))}
      </>
    ),
    checkpoints: () => (
      <CheckpointsPanel
        client={client}
        projectId={projectId}
        headRev={headRev}
        names={names}
        activity={props.activity}
        onCommitted={onCommitted}
        onBeforeCommit={onBeforeCommit}
        onNotify={onNotify}
      />
    ),
  };

  const region = (id: ToolId, content: ReactNode) => (
    <section
      key={id}
      className="ws-tool"
      data-tool-panel={id}
      aria-label={TOOL_LABELS[id]}
      tabIndex={-1}
      hidden={tool !== id}
    >
      {content}
    </section>
  );

  return (
    <>
      {/* Mounted while hidden, or switching tools would drop unsaved edits. */}
      {region(
        "entities",
        inspector ? (
          <>
            <Button variant="ghost" size="sm" onClick={() => onSelectEntity(null)}>
              ‹ All records
            </Button>
            {inspector}
          </>
        ) : (
          tool === "entities" && (
            <EntityExplorer
              client={client}
              projectId={projectId}
              headRev={headRev}
              schemas={schemas}
              capabilities={capabilities}
              view={views.explorer}
              onViewChange={(explorer) => onViews(() => ({ explorer }))}
              onSelect={onSelectEntity}
            />
          )
        ),
      )}
      {tool !== "entities" && region(tool, panels[tool]())}
    </>
  );
}
