import { Button, Dialog } from "@kb.ui/react";
import { useRef, useState } from "react";
import type { AgentAccess, CliAgentAccess, McpAccess } from "../ipc/client";
import type { AgentStatus } from "../ipc/types";
import { AgentOnboarding } from "./AgentOnboarding";
import { AgentPicker } from "./AgentPicker";

export interface AgentsDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly agent?: AgentAccess;
  readonly mcp?: McpAccess;
  readonly status: AgentStatus | null;
  readonly onStatus: (status: AgentStatus) => void;
  /** The chat's agent programs. Without them there is only the API form. */
  readonly agents?: CliAgentAccess;
  /** There is a chat that a switch would end. */
  readonly losesChat?: boolean;
}

/** One place for the chat's own agent and for agents that connect from outside. */
export function AgentsDialog(props: AgentsDialogProps) {
  const { open, onClose, agent, status, onStatus, agents } = props;
  // Closing during a save would hide its failure.
  const [busy, setBusy] = useState(false);
  const popup = useRef<HTMLDivElement>(null);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      {/* The first control may be far down, and focusing it would scroll there. */}
      <Dialog.Content
        ref={popup}
        initialFocus={popup}
        title="Agent settings"
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Dialog.Body>
          {open && agent && !agents && (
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
          {open && agent && agents && (
            <AgentPicker {...props} agent={agent} agents={agents} onBusyChange={setBusy} />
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
