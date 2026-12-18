import { Tabs } from "@kb.ui/react";
import { type ReactNode, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { CapabilityDescriptor, CapabilityKind } from "../ipc/contracts";
import { BytesPanel } from "./BytesPanel";
import "./hex.css";

export type WorkspaceTab = "inspector" | "bytes";

const isTab = (value: unknown): value is WorkspaceTab => value === "inspector" || value === "bytes";

export interface HexDiffViewProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly romSize: number;
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly tab: WorkspaceTab;
  readonly onTabChange: (tab: WorkspaceTab) => void;
  readonly inspector: ReactNode;
}

/** Workspace tabs: the schema inspector beside read-only Layer 1 bytes. */
export function HexDiffView({
  client,
  projectId,
  headRev,
  romSize,
  capabilities,
  tab,
  onTabChange,
  inspector,
}: HexDiffViewProps) {
  const [offset, setOffset] = useState(0);

  const gated = (kind: CapabilityKind, panel: ReactNode) => {
    const cap = capabilities.find((c) => c.kind === kind);
    if (cap?.available) return panel;
    return (
      <p className="wb-empty">Not available for this game: {cap?.reason ?? "no reason given"}.</p>
    );
  };

  return (
    <Tabs value={tab} onValueChange={(value) => isTab(value) && onTabChange(value)} size="sm">
      {/* Focus returning here when the palette closes must not switch tabs. */}
      <Tabs.List aria-label="Workspace views" activateOnFocus={false}>
        <Tabs.Tab value="inspector">Inspector</Tabs.Tab>
        <Tabs.Tab value="bytes">Bytes</Tabs.Tab>
      </Tabs.List>
      {/* Mounted while hidden, or switching tabs would drop unsaved edits. */}
      <Tabs.Panel value="inspector" keepMounted>
        {inspector}
      </Tabs.Panel>
      <Tabs.Panel value="bytes">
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
    </Tabs>
  );
}
