import { Dialog } from "@kb.ui/react";
import { useEffect, useState } from "react";
import type { AgentAccess } from "../ipc/client";
import type { AgentStatus } from "../ipc/types";
import { AgentOnboarding } from "./AgentOnboarding";

export interface AgentSetupDialogProps {
  readonly agent: AgentAccess;
  readonly open: boolean;
  readonly onClose: () => void;
}

/** Agent setup for when no project, and so no chat pane, is open. */
export function AgentSetupDialog({ agent, open, onClose }: AgentSetupDialogProps) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <Dialog.Content title="AI setup" data-theme="dark" className="crt-voice-reads">
        <Dialog.Body>{open ? <SavedSetup agent={agent} onClose={onClose} /> : null}</Dialog.Body>
      </Dialog.Content>
    </Dialog>
  );
}

function SavedSetup({ agent, onClose }: Omit<AgentSetupDialogProps, "open">) {
  /** Undefined while loading; null when the saved settings can't be read, so setup can repair them. */
  const [saved, setSaved] = useState<AgentStatus | null>();
  useEffect(() => {
    let active = true;
    agent.status().then(
      (status) => active && setSaved(status),
      () => active && setSaved(null),
    );
    return () => {
      active = false;
    };
  }, [agent]);

  if (saved === undefined) return <p className="wb-empty">Loading settings…</p>;
  return (
    <AgentOnboarding agent={agent} initialStatus={saved} onConfigured={onClose} onSkip={onClose} />
  );
}
