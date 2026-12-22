import { Badge, Button, Callout, CollectionList, CollectionRow, Dialog, Input } from "@kb.ui/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { ProjectListItem, RomLibraryEntry } from "../ipc/contracts";
import { failureReason, reopenProject } from "../project/openProject";
import { formatVersionLabel } from "../ui/versionLabel";
import {
  deleteProject,
  groupProjectsByBaseRom,
  listLibraryProjects,
  listRomLibrary,
  renameProject,
} from "./libraryApi";
import "./library.css";

export interface ProjectLibraryProps {
  readonly client: StudioClient;
  readonly activeProjectId?: string | null;
  readonly onOpened: (projectId: string) => void;
  readonly onDeleted?: (projectId: string) => void;
  readonly onNewProject?: () => void;
  readonly onOpenMcp?: () => void;
  readonly onOpenAiSetup?: () => void;
  readonly onBusyChange?: (busy: boolean) => void;
}

type LoadState =
  | { readonly status: "loading" }
  | {
      readonly status: "ready";
      readonly projects: readonly ProjectListItem[];
      readonly romLibrary: readonly RomLibraryEntry[];
    }
  | { readonly status: "failed"; readonly message: string };

const layerLabel = (layer: number, profileId: string | null) =>
  layer === 2 && profileId ? `Layer 2 · ${profileId}` : "Layer 1 · Generic";

export function ProjectLibrary(props: ProjectLibraryProps) {
  const {
    client,
    activeProjectId = null,
    onOpened,
    onDeleted,
    onNewProject,
    onOpenMcp,
    onOpenAiSetup,
  } = props;
  const [load, setLoad] = useState<LoadState>({ status: "loading" });
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ id: string; title: string } | null>(null);
  const [renameError, setRenameError] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ProjectListItem | null>(null);
  const mountedRef = useRef(false);

  const refresh = useCallback(async () => {
    try {
      const [projects, romLibrary] = await Promise.all([
        listLibraryProjects(client),
        listRomLibrary(client),
      ]);
      if (mountedRef.current) setLoad({ status: "ready", projects, romLibrary });
    } catch (err) {
      if (mountedRef.current) setLoad({ status: "failed", message: failureReason(err) });
    }
  }, [client]);

  useEffect(() => {
    mountedRef.current = true;
    void refresh();
    return () => {
      mountedRef.current = false;
    };
  }, [refresh]);

  const groups = useMemo(
    () => (load.status === "ready" ? groupProjectsByBaseRom(load.projects, load.romLibrary) : []),
    [load],
  );

  const runAction = async (id: string, task: () => Promise<void>) => {
    setBusyId(id);
    setError(null);
    props.onBusyChange?.(true);
    try {
      await task();
    } catch (err) {
      if (mountedRef.current) setError(failureReason(err));
    } finally {
      if (mountedRef.current) setBusyId(null);
      props.onBusyChange?.(false);
    }
  };

  const handleOpen = (id: string) =>
    void runAction(id, async () => {
      const openedId = await reopenProject(client, id);
      if (mountedRef.current) onOpened(openedId);
    });

  const cancelRename = () => {
    setEditing(null);
    setRenameError(null);
  };

  const handleSaveRename = async () => {
    if (!editing) return;
    if (!editing.title.trim()) {
      setRenameError("Enter a project name before saving.");
      return;
    }
    setRenameError(null);
    await runAction(editing.id, async () => {
      await renameProject(client, editing.id, editing.title);
      if (mountedRef.current) {
        setEditing(null);
        await refresh();
      }
    });
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    await runAction(deleteTarget.id, async () => {
      await deleteProject(client, deleteTarget.id);
      if (mountedRef.current) {
        setDeleteTarget(null);
        onDeleted?.(deleteTarget.id);
        await refresh();
      }
    });
  };

  const busy = busyId !== null;
  const editingId = editing?.id ?? null;
  const renameButtons = useRef(new Map<string, HTMLButtonElement>());
  const renamedIdRef = useRef<string | null>(null);
  // The editor replaces the Rename button, so closing it would drop keyboard focus.
  useEffect(() => {
    if (editingId !== null) renamedIdRef.current = editingId;
    else if (!busy && renamedIdRef.current !== null) {
      renameButtons.current.get(renamedIdRef.current)?.focus();
      renamedIdRef.current = null;
    }
  }, [busy, editingId]);
  const empty = load.status === "ready" && groups.length === 0;

  return (
    <div className="lib-root">
      <div className="lib-header">
        <p className="lib-lead">
          {empty
            ? "No projects yet. Create one from a .gba file to start."
            : "Projects are grouped by base ROM. Your original file is never modified."}
        </p>
        {onNewProject && (
          <Button variant="primary" size="sm" disabled={busy} onClick={onNewProject}>
            + New Project
          </Button>
        )}
      </div>

      {error && (
        <Callout role="alert" tone="danger" icon="!" title="Action failed">
          {error}
        </Callout>
      )}
      {load.status === "failed" && (
        <Callout
          role="alert"
          tone="danger"
          icon="!"
          title="Your library can't be read"
          actions={
            <Button variant="secondary" size="sm" onClick={() => void refresh()}>
              Try again
            </Button>
          }
        >
          {load.message}
        </Callout>
      )}

      {load.status === "ready" && groups.length > 0 && (
        <div className="lib-groups">
          {groups.map((g) => (
            <section
              key={g.baseSha}
              className="lib-group"
              aria-label={`${g.title} (${g.shortSha})`}
            >
              <div className="lib-group-header">
                <h3 className="lib-group-title crt-voice-names">{g.title}</h3>
                <div className="lib-meta">
                  <span className="crt-voice-counts" title={g.baseSha}>
                    {g.shortSha}
                  </span>
                  <Badge
                    tone={g.layer === 2 ? "success" : "warning"}
                    appearance="chip"
                    title={g.downgradeReason ?? undefined}
                  >
                    {layerLabel(g.layer, g.profileId)}
                  </Badge>
                </div>
              </div>
              <CollectionList density="dense" dividers>
                {g.projects.map((p) => {
                  const isEditing = editing?.id === p.id;
                  const isActive = p.id === activeProjectId;
                  return (
                    <CollectionRow
                      key={p.id}
                      title={
                        isEditing ? (
                          <div className="lib-rename-form">
                            <Input
                              label="Project name"
                              visuallyHidden
                              autoFocus
                              value={editing.title}
                              disabled={busy}
                              onChange={(e) => {
                                setRenameError(null);
                                setEditing({ id: p.id, title: e.target.value });
                              }}
                              onKeyDown={(e) => {
                                if (e.key === "Enter") void handleSaveRename();
                                if (e.key === "Escape") {
                                  // Only the rename ends, not the dialog around the library.
                                  e.stopPropagation();
                                  cancelRename();
                                }
                              }}
                            />
                            <Button
                              variant="primary"
                              size="sm"
                              disabled={busy}
                              onClick={() => void handleSaveRename()}
                            >
                              Save
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={busy}
                              onClick={cancelRename}
                            >
                              Cancel
                            </Button>
                            {renameError && (
                              <span role="alert" className="lib-meta">
                                {renameError}
                              </span>
                            )}
                          </div>
                        ) : (
                          p.title
                        )
                      }
                      description={
                        <span className="crt-voice-counts">
                          {formatVersionLabel(p.head_rev)} ·{" "}
                          {new Date(p.created_at * 1000).toLocaleDateString()}
                          {isActive ? " · open" : ""}
                        </span>
                      }
                      actions={
                        isEditing ? undefined : (
                          <div className="lib-row-actions">
                            <Button
                              variant={isActive ? "ghost" : "secondary"}
                              size="sm"
                              aria-label={`Open ${p.title}`}
                              loading={busyId === p.id}
                              disabled={busy}
                              focusableWhenDisabled
                              onClick={() => handleOpen(p.id)}
                            >
                              Open
                            </Button>
                            <Button
                              ref={(el) => {
                                if (el) renameButtons.current.set(p.id, el);
                                else renameButtons.current.delete(p.id);
                              }}
                              variant="ghost"
                              size="sm"
                              aria-label={`Rename ${p.title}`}
                              disabled={busy}
                              onClick={() => {
                                setRenameError(null);
                                setEditing({ id: p.id, title: p.title });
                              }}
                            >
                              Rename
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              aria-label={`Delete ${p.title}`}
                              disabled={busy}
                              onClick={() => setDeleteTarget(p)}
                            >
                              Delete
                            </Button>
                          </div>
                        )
                      }
                    />
                  );
                })}
              </CollectionList>
            </section>
          ))}
        </div>
      )}

      {(onOpenMcp || onOpenAiSetup) && (
        <div className="lib-footer-links">
          {onOpenMcp && (
            <Button variant="ghost" size="sm" onClick={onOpenMcp}>
              Connect MCP…
            </Button>
          )}
          {onOpenAiSetup && (
            <Button variant="ghost" size="sm" onClick={onOpenAiSetup}>
              AI setup…
            </Button>
          )}
        </div>
      )}

      <Dialog
        open={deleteTarget !== null}
        onOpenChange={(next) => !next && !busy && setDeleteTarget(null)}
      >
        <Dialog.Content title="Delete project" data-theme="dark" className="crt-voice-reads">
          <Dialog.Body>
            <p className="lib-lead">
              Delete <strong>{deleteTarget?.title}</strong>? Its revisions and metadata will be
              removed. The shared base ROM and sibling projects stay untouched.
            </p>
          </Dialog.Body>
          <Dialog.Actions>
            <Button variant="ghost" disabled={busy} onClick={() => setDeleteTarget(null)}>
              Cancel
            </Button>
            <Button
              variant="danger"
              loading={deleteTarget !== null && busyId === deleteTarget.id}
              disabled={busy}
              onClick={() => void handleConfirmDelete()}
            >
              Delete project
            </Button>
          </Dialog.Actions>
        </Dialog.Content>
      </Dialog>
    </div>
  );
}
