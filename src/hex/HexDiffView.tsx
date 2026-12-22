import { Tabs } from "@kb.ui/react";
import {
  type Dispatch,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  useRef,
  useState,
} from "react";
import { ProposalCard } from "../approvals/ProposalCard";
import { RevisionTimeline } from "../approvals/RevisionTimeline";
import { parseProposalPayload } from "../approvals/model";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import type { StudioClient } from "../ipc/client";
import type {
  CapabilityDescriptor,
  CapabilityKind,
  EntitySchema,
  ProposalSummary,
} from "../ipc/contracts";
import { FIRST_MAP_VIEW, type MapView } from "../map/mapModel";
import type { EntitySelection } from "../state/studioStore";
import { BytesPanel } from "./BytesPanel";
import { ChangesPanel, FIRST_COMPARISON } from "./ChangesPanel";
import { rowStart } from "./hexModel";
import "./hex.css";

export type WorkspaceTab = "inspector" | "bytes" | "changes" | "map" | "agent";

const isTab = (value: unknown): value is WorkspaceTab =>
  value === "inspector" ||
  value === "bytes" ||
  value === "changes" ||
  value === "map" ||
  value === "agent";

export interface HexDiffViewProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly romSize: number;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly proposals?: readonly ProposalSummary[];
  readonly schemas: readonly EntitySchema[];
  readonly onOpenEntity: (selection: EntitySelection) => void;
  readonly tab: WorkspaceTab;
  readonly onTabChange: (tab: WorkspaceTab) => void;
  readonly inspector: ReactNode;
  readonly map?: (view: MapView, onViewChange: Dispatch<SetStateAction<MapView>>) => ReactNode;
  readonly agent?: ReactNode;
  readonly inspectorTabRef?: RefObject<HTMLButtonElement | null>;
  readonly onCommitted?: (rev: number) => void | Promise<void>;
  /** Wraps every commit made here, since a new revision resets the inspector's draft. */
  readonly onBeforeCommit?: (run: () => void) => void;
  readonly onNotify?: (notice: InspectorNotice) => void;
}

/** Workspace tabs: the schema inspector beside read-only Layer 1 bytes and revision changes. */
export function HexDiffView({
  client,
  projectId,
  headRev,
  romSize,
  capabilities,
  proposals,
  schemas,
  onOpenEntity,
  tab,
  onTabChange,
  inspector,
  map,
  agent,
  inspectorTabRef,
  onCommitted,
  onBeforeCommit,
  onNotify,
}: HexDiffViewProps) {
  const [offset, setOffset] = useState(0);
  const [comparison, setComparison] = useState(FIRST_COMPARISON);
  const [mapView, setMapView] = useState(FIRST_MAP_VIEW);
  const bytesTab = useRef<HTMLButtonElement>(null);

  const gated = (kind: CapabilityKind, panel: ReactNode) => {
    const cap = capabilities.find((c) => c.kind === kind);
    if (cap?.available) return panel;
    return (
      <p className="wb-empty">Not available for this game: {cap?.reason ?? "no reason given"}.</p>
    );
  };

  // Record edits are reviewed on their own record; everything else has no better home here.
  const gameWide = (proposals ?? []).filter(({ status, patch_json }) => {
    if (status !== "pending") return false;
    const parsed = parseProposalPayload(patch_json);
    return !parsed.ok || parsed.value.kind !== "entity_fields";
  });

  return (
    <Tabs value={tab} onValueChange={(value) => isTab(value) && onTabChange(value)} size="sm">
      {/* Focus returning here when the palette closes must not switch tabs. */}
      <Tabs.List aria-label="Workspace views" activateOnFocus={false}>
        <Tabs.Tab value="inspector" ref={inspectorTabRef}>
          Inspector
        </Tabs.Tab>
        <Tabs.Tab value="bytes" ref={bytesTab}>
          Bytes
        </Tabs.Tab>
        <Tabs.Tab value="changes">Changes</Tabs.Tab>
        {map !== undefined && <Tabs.Tab value="map">Map</Tabs.Tab>}
        {agent && <Tabs.Tab value="agent">Agent Chat</Tabs.Tab>}
      </Tabs.List>
      {/* Mounted while hidden, or switching tabs would drop unsaved edits. */}
      <Tabs.Panel value="inspector" keepMounted>
        {gameWide.map((proposal) => (
          <ProposalCard
            key={proposal.id}
            projectId={projectId}
            headRev={headRev}
            proposal={proposal}
            client={client}
            onCommitted={onCommitted}
            onBeforeApprove={onBeforeCommit}
            onRejected={() => onCommitted?.(headRev)}
          />
        ))}
        {inspector}
      </Tabs.Panel>
      <Tabs.Panel value="bytes" data-tool-panel="bytes">
        {gated(
          "hex_inspect",
          <BytesPanel
            client={client}
            projectId={projectId}
            rev={headRev}
            romSize={romSize}
            offset={offset}
            onOffsetChange={setOffset}
          />,
        )}
      </Tabs.Panel>
      <Tabs.Panel value="changes" data-tool-panel="changes">
        {headRev > 0 && (
          <RevisionTimeline
            projectId={projectId}
            headRev={headRev}
            client={client}
            onCompareRevision={(rev) =>
              setComparison({ fromRev: rev, pinnedTo: null, pages: [0], pagedTo: headRev })
            }
            onCommitted={onCommitted}
            onBeforeRestore={onBeforeCommit}
            onNotify={onNotify}
          />
        )}
        {gated(
          "byte_diff",
          <ChangesPanel
            client={client}
            projectId={projectId}
            headRev={headRev}
            comparison={comparison}
            onCompare={setComparison}
            onShowBytes={(target) => {
              setOffset(rowStart(target));
              onTabChange("bytes");
              // The pressed button unmounts with its panel, which would drop keyboard focus.
              bytesTab.current?.focus();
            }}
            schemas={schemas}
            proposals={proposals ?? []}
            onOpenEntity={onOpenEntity}
          />,
        )}
      </Tabs.Panel>
      {map !== undefined && (
        <Tabs.Panel value="map">{gated("map_view", map(mapView, setMapView))}</Tabs.Panel>
      )}
      {agent && (
        <Tabs.Panel value="agent" keepMounted>
          {agent}
        </Tabs.Panel>
      )}
    </Tabs>
  );
}
