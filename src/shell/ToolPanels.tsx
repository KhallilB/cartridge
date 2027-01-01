import { Button } from "@kb.ui/react";
import { type ReactNode, useCallback, useRef, useState } from "react";
import { CheckpointsPanel } from "../approvals/CheckpointsPanel";
import { ProposalReviewBar } from "../approvals/ProposalReviewBar";
import { RevisionTimeline } from "../approvals/RevisionTimeline";
import type { AdjustmentStore } from "../approvals/adjustments";
import { useVersionNames } from "../approvals/useVersionNames";
import { BytesPanel } from "../hex/BytesPanel";
import { ChangesPanel, type Comparison, FIRST_COMPARISON } from "../hex/ChangesPanel";
import { rowStart } from "../hex/hexModel";
import { EntityExplorer, type ExplorerView } from "../inspector/EntityExplorer";
import { NewRecord } from "../inspector/NewRecord";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import { diagnosticText } from "../inspector/reconcile";
import type { MadeSuggestion, OnSending } from "../inspector/useSuggest";
import type { BeforeRestore, EditGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import type {
  CapabilityDescriptor,
  CapabilityKind,
  EntitySchema,
  ProposalSummary,
  StudioEvent,
} from "../ipc/types";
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
  readonly explorer: ExplorerView;
}

const FIRST_VIEWS: ToolViews = {
  offset: 0,
  bytesRev: null,
  comparison: FIRST_COMPARISON,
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
  readonly map: ReactNode;
  readonly onSelectEntity: (selection: EntitySelection | null) => void;
  readonly onCommitted: (rev: number) => void | Promise<void>;
  /** Wraps every commit made here, since a new version resets the open record's draft. */
  readonly onBeforeRestore: BeforeRestore;
  readonly onNotify: (notice: InspectorNotice) => void;
  readonly adjustments?: AdjustmentStore;
  /** The last suggestion made in Records, which takes the focus once it is listed. */
  readonly suggested: MadeSuggestion | null;
  readonly onSuggested: (made: MadeSuggestion) => void;
  readonly onSending?: OnSending;
  /** Guards what is typed in Records. */
  readonly recordEdits: EditGuard;
  /** Asks before what is typed in Records is lost. */
  readonly onLeaveRecord: (run: () => void) => void;
}

export function ToolPanels(props: ToolPanelsProps) {
  const { client, projectId, headRev, romSize, capabilities, schemas, proposals, scheme } = props;
  const { tool, views, onViews, onOpenTool, inspector, onSelectEntity } = props;
  const { onCommitted, onBeforeRestore, onNotify } = props;
  const { suggested } = props;
  const [creating, setCreating] = useState<string | null>(null);
  // Opening a record has asked about the form already.
  if (inspector && creating !== null) setCreating(null);
  const newSchema = inspector ? undefined : schemas.find(({ id }) => id === creating);
  const bar = useRef<HTMLDivElement>(null);
  const isWaiting = proposals.some(
    ({ id, status }) => id === suggested?.proposal.id && status === "pending",
  );
  const listsVersions = tool === "changes" || tool === "checkpoints";
  const names = useVersionNames(client, projectId, headRev, listsVersions);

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
    map: () => gated("map_view", () => props.map),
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
            onBeforeRestore={onBeforeRestore}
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
        onBeforeRestore={onBeforeRestore}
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
        <>
          <div ref={bar} className="crt-inspector-suggested" tabIndex={-1}>
            {suggested && isWaiting && suggested.warnings.length > 0 && (
              <SlimAlert tone="warning" title="Check this before you approve.">
                {suggested.warnings.map(diagnosticText).join(" ")}
              </SlimAlert>
            )}
            <ProposalReviewBar
              bundles
              focusOn={suggested?.proposal.id ?? null}
              projectId={projectId}
              headRev={headRev}
              schemas={schemas}
              proposals={proposals}
              adjustments={props.adjustments}
              client={client}
              focusAfter={bar}
              onCommitted={onCommitted}
              onBeforeApprove={(id, run, after) =>
                props.recordEdits.onBeforeCommit(run, id, bar, after)
              }
              onUnsavedChange={props.recordEdits.onUnsavedChange}
              onRejected={() => onCommitted(headRev)}
            />
          </div>
          {inspector ? (
            <>
              <Button variant="ghost" size="sm" onClick={() => onSelectEntity(null)}>
                ‹ All records
              </Button>
              {inspector}
            </>
          ) : newSchema ? (
            <NewRecord
              key={newSchema.id}
              client={client}
              projectId={projectId}
              rev={headRev}
              schema={newSchema}
              onUnsavedChange={props.recordEdits.onUnsavedChange}
              onReload={() => void onCommitted(headRev)}
              onCancel={() =>
                props.onLeaveRecord(() => {
                  setCreating(null);
                  onOpenTool("entities");
                })
              }
              onSending={props.onSending}
              onSuggested={(made) => {
                setCreating(null);
                props.onSuggested(made);
              }}
            />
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
                onCreate={setCreating}
              />
            )
          )}
        </>,
      )}
      {tool !== "entities" && region(tool, panels[tool]())}
    </>
  );
}
