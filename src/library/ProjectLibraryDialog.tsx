import { Button, Dialog } from "@kb.ui/react";
import { useState } from "react";
import { ProjectLibrary, type ProjectLibraryProps } from "./ProjectLibrary";

export interface ProjectLibraryDialogProps extends Omit<ProjectLibraryProps, "onBusyChange"> {
  readonly open: boolean;
  readonly onClose: () => void;
}

export function ProjectLibraryDialog({
  open,
  onClose,
  onOpened,
  onNewProject,
  onOpenMcp,
  onOpenAiSetup,
  ...rest
}: ProjectLibraryDialogProps) {
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <Dialog.Content title="Project library" data-theme="dark" className="crt-voice-reads">
        <Dialog.Body>
          <ProjectLibrary
            {...rest}
            onBusyChange={setBusy}
            onNewProject={
              onNewProject
                ? () => {
                    onClose();
                    onNewProject();
                  }
                : undefined
            }
            onOpenMcp={
              onOpenMcp
                ? () => {
                    onClose();
                    onOpenMcp();
                  }
                : undefined
            }
            onOpenAiSetup={
              onOpenAiSetup
                ? () => {
                    onClose();
                    onOpenAiSetup();
                  }
                : undefined
            }
            onOpened={(id) => {
              onClose();
              onOpened(id);
            }}
          />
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
