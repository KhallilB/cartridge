import { Button, Dialog } from "@kb.ui/react";
import { useState } from "react";
import { ProjectOpenPanel, type ProjectOpenPanelProps } from "./ProjectOpenPanel";

export interface ProjectOpenDialogProps extends Omit<ProjectOpenPanelProps, "onBusyChange"> {
  readonly open: boolean;
  readonly onClose: () => void;
}

export function ProjectOpenDialog({ open, onClose, onOpened, ...panel }: ProjectOpenDialogProps) {
  // Closing mid-import would hide its result, so dismissal waits for it.
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <Dialog.Content title="Open a project" data-theme="dark" className="crt-voice-reads">
        <Dialog.Body>
          <ProjectOpenPanel
            {...panel}
            onBusyChange={setBusy}
            onOpened={(projectId) => {
              onClose();
              onOpened(projectId);
            }}
          />
        </Dialog.Body>
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="ghost" disabled={busy} focusableWhenDisabled />}>
            Cancel
          </Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
