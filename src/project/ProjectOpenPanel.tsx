import { Button, Callout, CollectionList, CollectionRow } from "@kb.ui/react";
import { useCallback, useEffect, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type ProjectSummary, parseErrorPayload } from "../ipc/contracts";
import {
  type PickRom,
  fileName,
  importRom,
  listProjects,
  pickRomFile,
  reopenProject,
} from "./openProject";
import "./project.css";

export interface ProjectOpenPanelProps {
  readonly client: StudioClient;
  readonly onOpened: (projectId: string) => void;
  readonly pickRom?: PickRom;
  readonly onBusyChange?: (busy: boolean) => void;
}

type Action =
  | { readonly status: "idle" }
  | { readonly status: "importing" }
  | { readonly status: "reopening"; readonly projectId: string }
  | { readonly status: "failed"; readonly title: string; readonly message: string };

type Projects =
  | { readonly status: "loading" }
  | { readonly status: "ready"; readonly items: readonly ProjectSummary[] }
  | { readonly status: "failed"; readonly message: string };

const IDLE: Action = { status: "idle" };

/** Strips the runtime's error-class prefix, which means nothing to a reader. */
const reason = (err: unknown) =>
  parseErrorPayload(err).message.replace(/^invalid (params|input): /, "");

function importFailure(err: unknown, path: string | null): Action {
  if (parseErrorPayload(err).code === "ROM_ALREADY_IMPORTED") {
    return {
      status: "failed",
      title: "You already have this game",
      message: `Open it from the list instead: ${reason(err)}.`,
    };
  }
  const title = path ? `${fileName(path)} can't be opened` : "The file picker didn't open";
  return { status: "failed", title, message: reason(err) };
}

export function ProjectOpenPanel({
  client,
  onOpened,
  pickRom = pickRomFile,
  onBusyChange,
}: ProjectOpenPanelProps) {
  const [action, setAction] = useState<Action>(IDLE);
  const [projects, setProjects] = useState<Projects>({ status: "loading" });
  const mountedRef = useRef(false);
  const busyRef = useRef(false);
  const openRomRef = useRef<HTMLButtonElement>(null);

  const refresh = useCallback(async () => {
    let next: Projects;
    try {
      next = { status: "ready", items: await listProjects(client) };
    } catch (err) {
      next = { status: "failed", message: reason(err) };
    }
    if (mountedRef.current) setProjects(next);
  }, [client]);

  useEffect(() => {
    mountedRef.current = true;
    void refresh();
    return () => {
      mountedRef.current = false;
    };
  }, [refresh]);

  const run = async (
    started: Action,
    task: () => Promise<string | null>,
    describe: (err: unknown) => Action,
  ) => {
    if (busyRef.current) return;
    busyRef.current = true;
    onBusyChange?.(true);
    setAction(started);
    try {
      const projectId = await task();
      if (!mountedRef.current) return;
      setAction(IDLE);
      if (!projectId) return;
      onOpened(projectId);
      // A dialog reopened mid-close keeps this panel mounted, so its list must not go stale.
      void refresh();
    } catch (err) {
      if (!mountedRef.current) return;
      setAction(describe(err));
      void refresh();
    } finally {
      busyRef.current = false;
      onBusyChange?.(false);
    }
  };

  const openRom = () => {
    let path: string | null = null;
    return run(
      { status: "importing" },
      async () => {
        path = await pickRom();
        return path ? importRom(client, path) : null;
      },
      (err) => importFailure(err, path),
    );
  };

  const reopen = (project: ProjectSummary) =>
    run(
      { status: "reopening", projectId: project.id },
      () => reopenProject(client, project.id),
      (err) => ({
        status: "failed",
        title: `${project.title} can't be opened`,
        message: reason(err),
      }),
    );

  const retryList = () => {
    // A good answer removes the pressed button, so focus moves to one that stays.
    openRomRef.current?.focus();
    void refresh();
  };

  const busy = action.status === "importing" || action.status === "reopening";

  return (
    <div className="prj-open">
      <p className="prj-lead">
        Choose a .gba file. Cartridge works on its own copy and never changes the original.
      </p>
      <div>
        <Button
          ref={openRomRef}
          variant="primary"
          loading={action.status === "importing"}
          disabled={busy}
          focusableWhenDisabled
          onClick={() => void openRom()}
        >
          Open a ROM
        </Button>
      </div>

      {action.status === "failed" && (
        <Callout role="alert" tone="danger" icon="!" title={action.title}>
          {action.message}
        </Callout>
      )}

      {projects.status === "failed" && (
        <Callout
          role="alert"
          tone="danger"
          icon="!"
          title="Your projects can't be read"
          actions={
            <Button variant="secondary" size="sm" onClick={retryList}>
              Try again
            </Button>
          }
        >
          {projects.message}
        </Callout>
      )}

      {projects.status === "ready" && projects.items.length > 0 && (
        <section aria-label="Your projects">
          <h3 className="prj-heading crt-voice-names">Your projects</h3>
          <CollectionList density="dense" dividers>
            {projects.items.map((project) => (
              <CollectionRow
                key={project.id}
                title={project.title}
                description={
                  <span className="crt-voice-counts">
                    r{project.head_rev} · added{" "}
                    {new Date(project.created_at * 1000).toLocaleDateString()}
                  </span>
                }
                actions={
                  <Button
                    variant="secondary"
                    size="sm"
                    aria-label={`Open ${project.title}`}
                    loading={action.status === "reopening" && action.projectId === project.id}
                    disabled={busy}
                    focusableWhenDisabled
                    onClick={() => void reopen(project)}
                  >
                    Open
                  </Button>
                }
              />
            ))}
          </CollectionList>
        </section>
      )}
    </div>
  );
}
