import { Badge, Button, Callout, CollectionList, CollectionRow, Dialog, Input } from "@kb.ui/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { restoreRevision } from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import type { ProjectListItem, RomLibraryEntry } from "../ipc/contracts";
import { failureReason, reopenProject } from "../project/openProject";
import { useMakeRoom } from "../ui/useMakeRoom";
import { formatVersionLabel } from "../ui/versionLabel";
import {
  deleteProject,
  groupProjectsByBaseRom,
  listLibraryProjects,
  listRomLibrary,
  renameProject,
} from "./libraryApi";
import { type WayBack, findWayBack } from "./wayBack";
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

/** What slides when a project is added or deleted. */
const ROWS = ".lib-group li, .lib-group-header, .lib-footer-links";

type LoadState =
  | { readonly status: "loading" }
  | {
      readonly status: "ready";
      readonly projects: readonly ProjectListItem[];
      readonly romLibrary: readonly RomLibraryEntry[];
    }
  | { readonly status: "failed"; readonly message: string };

interface LockedProject extends WayBack {
  readonly id: string;
  readonly title: string;
  readonly why: string;
}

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
  const [locked, setLocked] = useState<LockedProject | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ id: string; title: string; error?: string } | null>(
    null,
  );
  const [deleteTarget, setDeleteTarget] = useState<ProjectListItem | null>(null);
  const cancelDelete = useRef<HTMLButtonElement>(null);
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
    setLocked(null);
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

  const handleOpen = ({ id, title }: ProjectListItem) =>
    void runAction(id, async () => {
      try {
        const openedId = await reopenProject(client, id);
        if (mountedRef.current) onOpened(openedId);
      } catch (err) {
        const wayBack = await findWayBack(client, id).catch(() => null);
        if (!wayBack) throw err;
        if (mountedRef.current) setLocked({ id, title, why: failureReason(err), ...wayBack });
      }
    });

  const goBack = ({ id, rev, headRev }: LockedProject) =>
    void runAction(id, async () => {
      await restoreRevision(client, id, rev, headRev);
      const openedId = await reopenProject(client, id);
      if (mountedRef.current) onOpened(openedId);
    });

  const editName = (next: typeof editing) => {
    setEditing(next);
    setError(null);
  };

  const handleSaveRename = async () => {
    if (!editing) return;
    if (!editing.title.trim()) {
      setEditing({ ...editing, error: "Enter a project name before saving." });
      return;
    }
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
      try {
        await deleteProject(client, deleteTarget.id);
      } finally {
        // A failure shows in the library, which this dialog covers.
        if (mountedRef.current) setDeleteTarget(null);
      }
      if (mountedRef.current) {
        onDeleted?.(deleteTarget.id);
        await refresh();
      }
    });
  };

  const root = useRef<HTMLDivElement>(null);
  useMakeRoom(root, ROWS);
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
    <div ref={root} className="lib-root">
      <div className="lib-header">
        <p className="lib-lead">
          {empty
            ? "No projects yet. Create one from a .gba file to start."
            : "Projects are grouped by game. Cartridge never changes your original file."}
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
      {locked && (
        <Callout
          role="alert"
          tone="danger"
          icon="!"
          title={`${locked.title} can't be opened at ${formatVersionLabel(locked.headRev)}`}
          actions={
            <Button variant="secondary" size="sm" onClick={() => goBack(locked)}>
              Go back to {locked.rev === 0 ? "the original game" : formatVersionLabel(locked.rev)}
            </Button>
          }
        >
          {locked.rev === 0 ? "The original game" : formatVersionLabel(locked.rev)} still opens.
          Going back saves it again as the newest version, and nothing is deleted. Why it can't be
          opened: {locked.why}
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

      {groups.map((g) => (
        <section key={g.baseSha} className="lib-group" aria-label={`${g.title} (${g.shortSha})`}>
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
                {g.layer === 2 ? "Game recognised" : "Game not recognised"}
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
                      <form
                        className="lib-rename-form"
                        onSubmit={(e) => {
                          e.preventDefault();
                          void handleSaveRename();
                        }}
                        onKeyDown={(e) => {
                          if (e.key !== "Escape" || busy) return;
                          // Only the rename ends, not the dialog around the library.
                          e.stopPropagation();
                          editName(null);
                        }}
                      >
                        <Input
                          label="Project name"
                          visuallyHidden
                          autoFocus
                          value={editing.title}
                          disabled={busy}
                          onChange={(e) => editName({ id: p.id, title: e.target.value })}
                        />
                        <Button type="submit" variant="primary" size="sm" disabled={busy}>
                          Save
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={busy}
                          onClick={() => editName(null)}
                        >
                          Cancel
                        </Button>
                        {editing.error && (
                          <span role="alert" className="lib-meta">
                            {editing.error}
                          </span>
                        )}
                      </form>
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
                          onClick={() => handleOpen(p)}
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
                          onClick={() => editName({ id: p.id, title: p.title })}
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

      {(onOpenMcp || onOpenAiSetup) && (
        <div className="lib-footer-links">
          {onOpenMcp && (
            <Button variant="ghost" size="sm" onClick={onOpenMcp}>
              Connect MCP…
            </Button>
          )}
          {onOpenAiSetup && (
            <Button variant="ghost" size="sm" onClick={onOpenAiSetup}>
              Agent settings…
            </Button>
          )}
        </div>
      )}

      <Dialog
        open={deleteTarget !== null}
        onOpenChange={(next) => !next && !busy && setDeleteTarget(null)}
      >
        <Dialog.Content
          title="Delete project"
          data-theme="dark"
          className="crt-voice-reads"
          initialFocus={cancelDelete}
        >
          {/* biome-ignore lint/a11y/useSemanticElements: Dialog.Body scrolls, and draws a div. */}
          <Dialog.Body tabIndex={0} role="region" aria-label="What deleting does">
            <p className="lib-lead">
              Delete <strong>{deleteTarget?.title}</strong>? Its versions and checkpoints will be
              removed. The game file and its other projects stay.
            </p>
          </Dialog.Body>
          <Dialog.Actions>
            <Button
              ref={cancelDelete}
              variant="ghost"
              disabled={busy}
              onClick={() => setDeleteTarget(null)}
            >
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
