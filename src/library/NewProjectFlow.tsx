import { Badge, Button, Callout, CollectionList, CollectionRow, Dialog, Input } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { RomLibraryEntry, RomProbeResult } from "../ipc/contracts";
import { type PickRom, failureReason, pickRomFile } from "../project/openProject";
import {
  createProjectFromBase,
  importNewProject,
  listRomLibrary,
  probeRom,
  suggestProjectTitle,
} from "./libraryApi";
import "./library.css";

export interface NewProjectFlowProps {
  readonly client: StudioClient;
  readonly pickRom?: PickRom;
  readonly onCreated: (projectId: string) => void;
  readonly onBusyChange?: (busy: boolean) => void;
}

type Selection =
  | { readonly kind: "base"; readonly sha256: string; readonly existingCount: number }
  | { readonly kind: "file"; readonly path: string };

type ProbeState =
  | { readonly status: "idle" }
  | { readonly status: "probing" }
  | { readonly status: "ready"; readonly selection: Selection; readonly result: RomProbeResult }
  | { readonly status: "failed"; readonly message: string };

export function NewProjectFlow({
  client,
  pickRom = pickRomFile,
  onCreated,
  onBusyChange,
}: NewProjectFlowProps) {
  const [library, setLibrary] = useState<readonly RomLibraryEntry[]>([]);
  const [libraryError, setLibraryError] = useState<string | null>(null);
  const [probe, setProbe] = useState<ProbeState>({ status: "idle" });
  const [title, setTitle] = useState("");
  const [titleError, setTitleError] = useState<string | null>(null);
  const [createError, setCreateError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const mountedRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    void listRomLibrary(client)
      .then((items) => {
        if (mountedRef.current) setLibrary(items);
      })
      .catch((err) => {
        if (mountedRef.current) setLibraryError(failureReason(err));
      });
    return () => {
      mountedRef.current = false;
    };
  }, [client]);

  const runProbe = async (selection: Selection) => {
    setProbe({ status: "probing" });
    setCreateError(null);
    setTitleError(null);
    onBusyChange?.(true);
    try {
      const source =
        selection.kind === "base"
          ? { base_blob_sha256: selection.sha256 }
          : { rom_path: selection.path };
      const result = await probeRom(client, source);
      if (!mountedRef.current) return;
      const count = selection.kind === "base" ? selection.existingCount : 0;
      setTitle(suggestProjectTitle(result.header.title || result.profile_title || "", count));
      setProbe({ status: "ready", selection, result });
    } catch (err) {
      if (mountedRef.current) setProbe({ status: "failed", message: failureReason(err) });
    } finally {
      onBusyChange?.(false);
    }
  };

  const handlePickFile = async () => {
    try {
      const path = await pickRom();
      if (path) await runProbe({ kind: "file", path });
    } catch (err) {
      if (mountedRef.current) setProbe({ status: "failed", message: failureReason(err) });
    }
  };

  const handleCreate = async () => {
    if (probe.status !== "ready" || creating) return;
    if (!title.trim()) {
      setTitleError("Enter a project name before creating.");
      return;
    }
    setTitleError(null);
    setCreateError(null);
    setCreating(true);
    onBusyChange?.(true);
    try {
      const id =
        probe.selection.kind === "base"
          ? await createProjectFromBase(client, probe.selection.sha256, title)
          : await importNewProject(client, probe.selection.path, title);
      if (mountedRef.current) onCreated(id);
    } catch (err) {
      if (mountedRef.current) setCreateError(failureReason(err));
    } finally {
      if (mountedRef.current) setCreating(false);
      onBusyChange?.(false);
    }
  };

  const busy = probe.status === "probing" || creating;

  return (
    <div className="lib-root">
      <div className="lib-header">
        <p className="lib-lead">
          Choose an existing base ROM or import a new .gba file. Cartridge verifies it before
          creating rev 0.
        </p>
        <Button variant="secondary" size="sm" disabled={busy} onClick={() => void handlePickFile()}>
          Choose .gba file
        </Button>
      </div>

      {libraryError && probe.status === "idle" && (
        <Callout role="alert" tone="danger" icon="!" title="Imported ROMs can't be listed">
          {libraryError}
        </Callout>
      )}
      {library.length > 0 && probe.status !== "ready" && (
        <section aria-label="Imported base ROMs" className="lib-group">
          <h3 className="lib-group-title crt-voice-names">Use an existing base ROM</h3>
          <CollectionList density="dense" dividers>
            {library.map((entry) => {
              const name = entry.header?.title.trim() || entry.profile_title || "Untitled ROM";
              return (
                <CollectionRow
                  key={entry.base_blob_sha256}
                  title={name}
                  description={
                    <span className="crt-voice-counts">
                      {entry.base_blob_sha256.slice(0, 8)} · {entry.project_count} project
                      {entry.project_count === 1 ? "" : "s"}
                    </span>
                  }
                  actions={
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={busy}
                      aria-label={`Use ${name}`}
                      onClick={() =>
                        void runProbe({
                          kind: "base",
                          sha256: entry.base_blob_sha256,
                          existingCount: entry.project_count,
                        })
                      }
                    >
                      Use
                    </Button>
                  }
                />
              );
            })}
          </CollectionList>
        </section>
      )}

      {probe.status === "probing" && <p className="lib-lead">Verifying ROM header…</p>}

      {probe.status === "failed" && (
        <Callout role="alert" tone="danger" icon="!" title="ROM could not be verified">
          {probe.message}
        </Callout>
      )}

      {probe.status === "ready" && (
        <div className="lib-group">
          <div className="lib-group-header">
            <h3 className="lib-group-title crt-voice-names">
              {probe.result.header.title || "Untitled ROM"}
            </h3>
            <div className="lib-meta">
              <span className="crt-voice-counts" title={probe.result.header.sha256}>
                {probe.result.header.sha256.slice(0, 8)}
              </span>
              <Badge tone={probe.result.layer === 2 ? "success" : "warning"} appearance="chip">
                {probe.result.layer === 2 && probe.result.profile_id
                  ? `Layer 2 · ${probe.result.profile_id}`
                  : "Layer 1 · Generic"}
              </Badge>
            </div>
          </div>
          {probe.result.layer === 1 && probe.result.downgrade_reason && (
            <Callout tone="warning" icon="!" title="Running in Layer 1 generic mode">
              {probe.result.downgrade_reason}
            </Callout>
          )}
          <Input
            label="Project name"
            value={title}
            disabled={creating}
            onChange={(e) => {
              setTitleError(null);
              setTitle(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleCreate();
            }}
          />
          {titleError && (
            <span role="alert" className="lib-meta">
              {titleError}
            </span>
          )}
          {createError && (
            <Callout role="alert" tone="danger" icon="!" title="Could not create project">
              {createError}
            </Callout>
          )}
          <div className="lib-row-actions">
            <Button
              variant="primary"
              size="sm"
              loading={creating}
              disabled={creating}
              onClick={() => void handleCreate()}
            >
              Create project
            </Button>
            <Button
              variant="ghost"
              size="sm"
              disabled={creating}
              onClick={() => {
                setProbe({ status: "idle" });
                setTitleError(null);
                setCreateError(null);
              }}
            >
              Choose another ROM
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

export interface NewProjectDialogProps extends Omit<NewProjectFlowProps, "onBusyChange"> {
  readonly open: boolean;
  readonly onClose: () => void;
}

export function NewProjectDialog({ open, onClose, onCreated, ...rest }: NewProjectDialogProps) {
  const [busy, setBusy] = useState(false);
  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <Dialog.Content title="New project" data-theme="dark" className="crt-voice-reads">
        <Dialog.Body>
          <NewProjectFlow
            {...rest}
            onBusyChange={setBusy}
            onCreated={(id) => {
              onClose();
              onCreated(id);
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
