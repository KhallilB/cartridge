import { Button, Dialog } from "@kb.ui/react";
import { useState } from "react";
import type { AgentAccess, McpAccess } from "../ipc/client";
import type { AgentStatus } from "../ipc/types";
import { McpConnectionDetails } from "../mcp/McpConnectionPanel";
import { AgentOnboarding } from "./AgentOnboarding";

export interface AgentsDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly agent?: AgentAccess;
  readonly mcp?: McpAccess;
  readonly status: AgentStatus | null;
  readonly onStatus: (status: AgentStatus) => void;
}

/** One place for the chat's own agent and for agents that connect from outside. */
export function AgentsDialog({ open, onClose, agent, mcp, status, onStatus }: AgentsDialogProps) {
  // Closing during a save would hide its failure.
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <Dialog.Content
        title="Agent settings"
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Dialog.Body>
          {open && agent && (
            <AgentOnboarding
              agent={agent}
              initialStatus={status}
              onBusyChange={setBusy}
              onConfigured={(next) => {
                onStatus(next);
                onClose();
              }}
            />
          )}
          {open && mcp && (
            <section aria-labelledby="outside-agents">
              <h2 id="outside-agents" className="crt-agent-onboarding-title crt-voice-names">
                Use an agent you already run
              </h2>
              <p className="wb-palette-meta">
                Run one command in a terminal to let that agent work in Cartridge.
              </p>
              <McpConnectionDetails access={mcp} />
            </section>
          )}
        </Dialog.Body>
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="ghost" disabled={busy} focusableWhenDisabled />}>
            Close
          </Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
