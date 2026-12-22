import { Button, type ToastManager, Tooltip } from "@kb.ui/react";
import { useId, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { ProjectSnapshot, ProjectSummary } from "../ipc/contracts";
import { formatVersionLabel } from "../ui/versionLabel";
import {
  type PickPatchDestination,
  exportPatch,
  patchDestination,
  pickPatchFile,
  suggestPatchName,
} from "./exportPatch";
import { failureReason, fileName } from "./openProject";

/** One notification per export: each step replaces the one before it. */
const TOAST_ID = "patch-export";

export interface ExportPatchButtonProps {
  readonly client: StudioClient;
  /** Null until a project is open; the button stays in place so a running export keeps its state. */
  readonly project: ProjectSnapshot | null;
  readonly toasts: ToastManager;
  readonly pickDestination?: PickPatchDestination;
}

function blockedReason(project: ProjectSnapshot | null): string | null {
  if (!project) return "Available once a game is loaded";
  const capability = project.capabilities.find((cap) => cap.kind === "patch_export");
  if (capability?.available) return null;
  return capability?.reason ?? "This project can't be exported";
}

export interface ExportPatchAction {
  readonly busy: boolean;
  readonly disabled: boolean;
  readonly reason: string | null;
  readonly onExport: () => void;
}

export function useExportPatch({
  client,
  project,
  toasts,
  pickDestination = pickPatchFile,
}: ExportPatchButtonProps): ExportPatchAction {
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const blocked = blockedReason(project);

  const fail = (title: string, err: unknown) =>
    toasts.add({
      id: TOAST_ID,
      type: "error",
      priority: "high",
      timeout: 0,
      title,
      description: failureReason(err),
    });

  const run = async (summary: ProjectSummary) => {
    let picked: string | null;
    try {
      picked = await pickDestination(suggestPatchName(summary));
    } catch (err) {
      fail("The save dialog didn't open", err);
      return;
    }
    if (!picked) return;

    const destination = patchDestination(picked);
    const name = fileName(destination.path);
    toasts.add({
      id: TOAST_ID,
      type: "info",
      priority: "low",
      timeout: 0,
      title: `Exporting ${formatVersionLabel(summary.head_rev)}…`,
      description: `Writing and checking ${name}.`,
    });
    try {
      const exported = await exportPatch(client, summary, destination);
      toasts.add({
        id: TOAST_ID,
        type: "success",
        priority: "low",
        timeout: 6000,
        title: "Patch exported",
        description: `${formatVersionLabel(exported.target_rev)} is saved as ${fileName(exported.path)}.`,
      });
    } catch (err) {
      fail(`${name} wasn't exported`, err);
    }
  };

  const start = async () => {
    if (!project || blocked || busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    toasts.close(TOAST_ID);
    try {
      await run(project.project);
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  return {
    busy,
    disabled: blocked !== null,
    reason: blocked,
    onExport: () => {
      void start();
    },
  };
}

export function ExportPatchButton(props: ExportPatchButtonProps) {
  const reasonId = useId();
  const { busy, reason: blocked, onExport: start } = useExportPatch(props);

  return (
    <>
      <Tooltip content={blocked ?? "Export the latest version as a .bps file"}>
        <Button
          variant="secondary"
          size="sm"
          loading={busy}
          disabled={blocked !== null}
          focusableWhenDisabled
          aria-describedby={blocked ? reasonId : undefined}
          onClick={() => void start()}
        >
          Export patch…
        </Button>
      </Tooltip>
      {blocked && (
        <span id={reasonId} hidden>
          {blocked}
        </span>
      )}
    </>
  );
}
