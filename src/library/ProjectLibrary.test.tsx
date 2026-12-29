// @vitest-environment jsdom
import { Dialog } from "@kb.ui/react";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { stubMotion, stubPlaces } from "../testing/fakeMotion";
import { ProjectLibrary } from "./ProjectLibrary";

afterEach(cleanup);

const SHA_A = "aa".repeat(32);
const SHA_B = "bb".repeat(32);

const HEADER_A = {
  platform_id: "gba",
  title: "CLEAN_HB_A",
  game_code: "CHA0",
  maker_code: "00",
  version: 0,
  header_checksum_valid: true,
  rom_size: 16384,
  sha256: SHA_A,
};

const HEADER_B = {
  platform_id: "gba",
  title: "CLEAN_HB_B",
  game_code: "CHB0",
  maker_code: "00",
  version: 0,
  header_checksum_valid: true,
  rom_size: 32768,
  sha256: SHA_B,
};

const sampleProjects = () => [
  {
    id: "p-1",
    title: "Balanced Run",
    base_blob_sha256: SHA_A,
    head_rev: 3,
    created_at: 1_700_000_200,
    header: HEADER_A,
    layer: 2,
    profile_id: "clean-hb-a",
    profile_title: "Clean HB A",
    downgrade_reason: null,
  },
  {
    id: "p-2",
    title: "Hard Mode",
    base_blob_sha256: SHA_A,
    head_rev: 0,
    created_at: 1_700_000_100,
    header: HEADER_A,
    layer: 2,
    profile_id: "clean-hb-a",
    profile_title: "Clean HB A",
    downgrade_reason: null,
  },
  {
    id: "p-3",
    title: "Generic Probe",
    base_blob_sha256: SHA_B,
    head_rev: 1,
    created_at: 1_700_000_050,
    header: HEADER_B,
    layer: 1,
    profile_id: null,
    profile_title: null,
    downgrade_reason: "no profile matched",
  },
];

const sampleLibrary = () => [
  {
    base_blob_sha256: SHA_A,
    project_count: 2,
    latest_created_at: 1_700_000_200,
    header: HEADER_A,
    layer: 2,
    profile_id: "clean-hb-a",
    profile_title: "Clean HB A",
    downgrade_reason: null,
  },
  {
    base_blob_sha256: SHA_B,
    project_count: 1,
    latest_created_at: 1_700_000_050,
    header: HEADER_B,
    layer: 1,
    profile_id: null,
    profile_title: null,
    downgrade_reason: "no profile matched",
  },
];

function setup(
  overrides: {
    projects?: ReturnType<typeof sampleProjects>;
    library?: ReturnType<typeof sampleLibrary>;
    onOpenMcp?: () => void;
    onOpenAiSetup?: () => void;
    onNewProject?: () => void;
    activeProjectId?: string | null;
    onDialogChange?: (open: boolean) => void;
    failing?: string;
  } = {},
) {
  let projects = overrides.projects ?? sampleProjects();
  const library = overrides.library ?? sampleLibrary();
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    if (name === overrides.failing) throw { code: "INTERNAL", message: "disk is full" };
    switch (name) {
      case "project_list":
        return { items: projects, next_offset: null };
      case "rom_library_list":
        return { items: library, next_offset: null };
      case "project_open":
        return {
          project: projects.find((p) => p.id === params.project_id) ?? projects[0],
          header: HEADER_A,
          head_blob_sha256: SHA_A,
          capabilities: [],
        };
      case "project_rename": {
        projects = projects.map((p) =>
          p.id === params.project_id ? { ...p, title: String(params.title) } : p,
        );
        return projects.find((p) => p.id === params.project_id);
      }
      case "project_delete": {
        const target = projects.find((p) => p.id === params.project_id);
        projects = projects.filter((p) => p.id !== params.project_id);
        return {
          deleted_project_id: params.project_id,
          base_blob_sha256: target?.base_blob_sha256,
        };
      }
      default:
        throw { code: "UNKNOWN_COMMAND", message: name };
    }
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onOpened = vi.fn();
  const view = (
    <ProjectLibrary
      client={client}
      activeProjectId={overrides.activeProjectId ?? null}
      onOpened={onOpened}
      onNewProject={overrides.onNewProject}
      onOpenMcp={overrides.onOpenMcp}
      onOpenAiSetup={overrides.onOpenAiSetup}
    />
  );
  const { onDialogChange } = overrides;
  render(
    onDialogChange ? (
      <Dialog open onOpenChange={onDialogChange}>
        <Dialog.Content title="Project library">{view}</Dialog.Content>
      </Dialog>
    ) : (
      view
    ),
  );
  return { invokeCommand, onOpened };
}

describe("ProjectLibrary", () => {
  it("renders empty-state landing view with New Project and optional setup links", async () => {
    const onNewProject = vi.fn();
    const onOpenMcp = vi.fn();
    const onOpenAiSetup = vi.fn();
    setup({ projects: [], library: [], onNewProject, onOpenMcp, onOpenAiSetup });

    expect(await screen.findByText(/No projects yet/i)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /New Project/i }));
    expect(onNewProject).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: /Connect MCP/i }));
    expect(onOpenMcp).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: /Agent settings/ }));
    expect(onOpenAiSetup).toHaveBeenCalledTimes(1);
  });

  it("groups projects by game with short SHA, layer badge, and revision count", async () => {
    setup();

    const groupA = await screen.findByRole("region", { name: /CLEAN_HB_A/i });
    expect(within(groupA).getByText(SHA_A.slice(0, 8))).toBeTruthy();
    expect(within(groupA).getByText("Game recognised")).toBeTruthy();
    expect(within(groupA).getByText("Balanced Run")).toBeTruthy();
    expect(within(groupA).getByText("Hard Mode")).toBeTruthy();
    expect(within(groupA).getByText(/v3/)).toBeTruthy();

    const groupB = screen.getByRole("region", { name: /CLEAN_HB_B/i });
    expect(within(groupB).getByText(SHA_B.slice(0, 8))).toBeTruthy();
    expect(within(groupB).getByText("Game not recognised")).toBeTruthy();
    expect(within(groupB).getByText("Generic Probe")).toBeTruthy();
  });

  it("switches to an existing project on Open click", async () => {
    const { invokeCommand, onOpened } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Open Balanced Run" }));

    await waitFor(() => expect(onOpened).toHaveBeenCalledWith("p-1"));
    expect(invokeCommand).toHaveBeenCalledWith("project_open", { project_id: "p-1" });
  });

  it("supports inline rename and fails closed on empty or whitespace-only titles", async () => {
    const { invokeCommand } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Rename Balanced Run" }));

    const input = screen.getByRole("textbox", { name: /Project name/i });
    fireEvent.change(input, { target: { value: "   " } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(invokeCommand).not.toHaveBeenCalledWith("project_rename", expect.anything());

    fireEvent.change(input, { target: { value: "Rebalanced v2" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(invokeCommand).toHaveBeenCalledWith("project_rename", {
        project_id: "p-1",
        title: "Rebalanced v2",
      }),
    );
    expect(await screen.findByText("Rebalanced v2")).toBeTruthy();
  });

  it("moves focus into the rename editor and back to Rename when it closes", async () => {
    setup();
    const rename = () => screen.findByRole("button", { name: "Rename Balanced Run" });
    const editor = () => screen.getByRole("textbox", { name: /Project name/i });
    fireEvent.click(await rename());
    expect(document.activeElement).toBe(editor());

    fireEvent.keyDown(editor(), { key: "Escape" });
    const afterCancel = await rename();
    expect(document.activeElement).toBe(afterCancel);

    fireEvent.click(await rename());
    fireEvent.submit(editor());
    const afterSave = await rename();
    await waitFor(() => expect(document.activeElement).toBe(afterSave));
  });

  it("cancels a rename on Escape without closing the dialog around it", async () => {
    const onDialogChange = vi.fn();
    setup({ onDialogChange });
    for (const [role, name] of [
      ["textbox", /Project name/i],
      ["button", "Save"],
    ] as const) {
      fireEvent.click(await screen.findByRole("button", { name: "Rename Balanced Run" }));
      fireEvent.keyDown(screen.getByRole(role, { name }), { key: "Escape" });

      expect(onDialogChange).not.toHaveBeenCalled();
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Rename Balanced Run" }),
      );
    }
  });

  it("drops a failed rename's error once the rename is cancelled", async () => {
    setup({ failing: "project_rename" });
    fireEvent.click(await screen.findByRole("button", { name: "Rename Balanced Run" }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");

    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("closes the confirmation when a delete fails, so its error can be read", async () => {
    setup({ failing: "project_delete" });
    fireEvent.click(await screen.findByRole("button", { name: "Delete Hard Mode" }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete project" }));

    expect((await screen.findByRole("alert")).textContent).toContain("disk is full");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("Hard Mode")).toBeTruthy();
  });

  it("lets the keyboard reach the delete warning, to scroll it", async () => {
    setup();
    fireEvent.click(await screen.findByRole("button", { name: "Delete Hard Mode" }));

    const dialog = await screen.findByRole("dialog");
    const warning = within(dialog).getByRole("region", { name: "What deleting does" });
    expect(warning.textContent).toContain("The game file and its other projects stay.");
    expect(warning.tabIndex).toBe(0);
    // Opening still lands on the safe button, not on the warning or Delete.
    const cancel = within(dialog).getByRole("button", { name: "Cancel" });
    await waitFor(() => expect(document.activeElement).toBe(cancel));
  });

  it("requires confirmation before deleting and says the game file stays", async () => {
    const { invokeCommand } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Delete Hard Mode" }));

    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("The game file and its other projects stay.");

    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(invokeCommand).not.toHaveBeenCalledWith("project_delete", expect.anything());

    fireEvent.click(screen.getByRole("button", { name: "Delete Hard Mode" }));
    const dialogAgain = await screen.findByRole("dialog");
    fireEvent.click(within(dialogAgain).getByRole("button", { name: "Delete project" }));

    await waitFor(() =>
      expect(invokeCommand).toHaveBeenCalledWith("project_delete", { project_id: "p-2" }),
    );
    await waitFor(() => expect(screen.queryByText("Hard Mode")).toBeNull());
    expect(screen.getByText("Balanced Run")).toBeTruthy();
  });

  it("closes the gap a deleted project leaves, down to the next game", async () => {
    const motion = stubMotion();
    stubPlaces((el) => ({
      top: Math.max(0, [...document.querySelectorAll<HTMLElement>("li")].indexOf(el)) * 30,
    }));
    setup();
    const remove = await screen.findByRole("button", { name: "Delete Hard Mode" });
    const row = (name: string) => screen.getByText(name).closest("li");
    const [stays, goes, below] = [row("Balanced Run"), row("Hard Mode"), row("Generic Probe")];
    act(motion.layout);
    expect(motion.running(below)).toEqual([]);

    fireEvent.click(remove);
    fireEvent.click(await screen.findByRole("button", { name: "Delete project" }));
    await waitFor(() => expect(goes?.inert).toBe(true));
    act(motion.layout);
    expect(motion.running(below)[0]?.frames[0]?.translate).toBe("0px 30px");
    expect(motion.running(stays)).toEqual([]);
    motion.restore();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
});
