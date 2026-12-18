import { Dialog } from "@kb.ui/react";
import { useRef } from "react";
import { ProjectOpenPanel, type ProjectOpenPanelProps } from "./ProjectOpenPanel";

export interface ProjectOpenDialogProps extends Omit<ProjectOpenPanelProps, "onBusyChange"> {
  readonly open: boolean;
  readonly onClose: () => void;
}

export function ProjectOpenDialog({ open, onClose, onOpened, ...panel }: ProjectOpenDialogProps) {
  // Closing mid-import would hide its result, so dismissal waits for it.
  const busyRef = useRef(false);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busyRef.current && onClose()}>
      <Dialog.Content title="Open a project" data-theme="dark" className="crt-voice-reads">
        <Dialog.Body>
          <ProjectOpenPanel
            {...panel}
            onBusyChange={(busy) => {
              busyRef.current = busy;
            }}
            onOpened={(projectId) => {
              onClose();
              onOpened(projectId);
            }}
          />
        </Dialog.Body>
      </Dialog.Content>
    </Dialog>
  );
}
