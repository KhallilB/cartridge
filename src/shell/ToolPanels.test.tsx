// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { CapabilityDescriptor } from "../ipc/contracts";
import { MapViewer } from "../map/MapViewer";
import { createMapStore } from "../map/mapStore";
import { fakeMapRecord } from "../testing/fakeMaps";
import { stubStageSize } from "../testing/fakeStage";
import { ToolPanels, type ToolPanelsProps, useToolViews } from "./ToolPanels";
import type { ToolId } from "./layout";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const CAPABILITIES: readonly CapabilityDescriptor[] = [
  { kind: "hex_inspect", available: true, reason: null },
  { kind: "byte_diff", available: true, reason: null },
  { kind: "map_view", available: true, reason: null },
];

type Params = Record<string, unknown>;

const region = (p: Params) => ({
  ...p,
  bytes: Array.from({ length: Number(p.len) }, (_, i) => (Number(p.offset) / 1024 + i) & 0xff),
});

function setup(options: {
  tool: ToolId;
  headRev?: number;
  romSize?: number;
  capabilities?: readonly CapabilityDescriptor[];
  respond?: (name: string, params: Params) => unknown;
  onBeforeRestore?: ToolPanelsProps["onBeforeRestore"];
}) {
  const invokeCommand = vi.fn(async (name: string, params: Params) =>
    (options.respond ?? ((_: string, p: Params) => region(p)))(name, params),
  );
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onOpenTool = vi.fn();
  const mapStore = createMapStore();
  function Panels({ tool, headRev }: { tool: ToolId; headRev: number }) {
    const [views, setViews] = useToolViews("p-1");
    return (
      <ToolPanels
        client={client}
        projectId="p-1"
        headRev={headRev}
        romSize={options.romSize ?? 2500}
        capabilities={options.capabilities ?? CAPABILITIES}
        schemas={[]}
        proposals={[]}
        activity={[]}
        tool={tool}
        views={views}
        onViews={setViews}
        onOpenTool={onOpenTool}
        suggested={null}
        onSuggested={() => {}}
        recordEdits={{ onUnsavedChange: () => {}, onBeforeCommit: (run) => run() }}
        onLeaveRecord={(run) => run()}
        inspector={<input aria-label="Unsaved field" />}
        map={
          <MapViewer
            client={client}
            projectId="p-1"
            headRev={headRev}
            store={mapStore}
            onSelectLinkedEntity={() => {}}
            schemas={[]}
            capabilities={[]}
            edits={{
              onSaving: () => {},
              hasOwn: () => false,
              onStay: () => {},
              onLeave: (run) => run(),
              onStep: (run) => run(),
              onBeforeCommit: (run) => run(),
              onUnsavedChange: () => {},
            }}
            onCommitted={() => {}}
            onNotify={() => {}}
          />
        }
        onSelectEntity={() => {}}
        onCommitted={() => {}}
        onBeforeRestore={options.onBeforeRestore ?? ((run) => run())}
        onNotify={() => {}}
      />
    );
  }
  const view = (tool: ToolId, headRev = options.headRev ?? 0) => (
    <Panels tool={tool} headRev={headRev} />
  );
  const { rerender } = render(view(options.tool));
  const show = (tool: ToolId, headRev?: number) => rerender(view(tool, headRev));
  // Without the versions' names, which both version lists ask for alongside.
  const params = () =>
    invokeCommand.mock.calls.filter(([n]) => n !== "revision_list").map(([, p]) => p);
  const count = (name: string) => invokeCommand.mock.calls.filter(([n]) => n === name).length;
  return { onOpenTool, show, params, count };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });

describe("Bytes", () => {
  it("pages through the ROM in bounded reads and stops at its end", async () => {
    const { params } = setup({ tool: "bytes", headRev: 4 });
    expect(await screen.findByText("0x00000000")).toBeTruthy();
    expect(params()).toEqual([{ project_id: "p-1", rev: 4, offset: 0, len: 1024 }]);

    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000800")).toBeTruthy();
    expect(params()[2]).toEqual({ project_id: "p-1", rev: 4, offset: 2048, len: 452 });
    expect(button("Next page").hasAttribute("disabled")).toBe(true);

    fireEvent.click(button("Previous page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
  });

  it("goes to a typed offset and explains one it can't use", async () => {
    const { params } = setup({ tool: "bytes" });
    await screen.findByText("0x00000000");
    const input = screen.getByLabelText("Go to offset");
    const go = (value: string) => {
      fireEvent.change(input, { target: { value } });
      fireEvent.submit(input);
    };
    go("0x5F8");
    expect(await screen.findByText("0x000005F0")).toBeTruthy();

    go("zz");
    expect(await screen.findByText(/hex offset/i)).toBeTruthy();
    go("9C4");
    expect(await screen.findByText(/ends at 0x000009C3/)).toBeTruthy();
    expect(params()).toHaveLength(2);
  });

  it("ignores a slow page that arrives after a newer one", async () => {
    const waiting: (() => void)[] = [];
    setup({
      tool: "bytes",
      respond: (_name, p) =>
        p.offset === 0
          ? new Promise((resolve) => waiting.push(() => resolve(region(p))))
          : region(p),
    });
    fireEvent.click(button("Next page"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
    for (const finish of waiting) finish();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByText("0x00000000")).toBeNull();
    expect(screen.getByText("0x00000400")).toBeTruthy();
  });

  it("labels bytes with the revision they came from while a newer one loads", async () => {
    const { show } = setup({
      tool: "bytes",
      headRev: 4,
      respond: (_name, p) => (p.rev === 4 ? region(p) : new Promise(() => {})),
    });
    expect(await screen.findByText(/^v4, 1024 bytes/)).toBeTruthy();
    show("bytes", 5);
    expect(screen.getByText(/^v4, 1024 bytes/)).toBeTruthy();
  });

  it("shows why bytes can't be read", async () => {
    setup({
      tool: "bytes",
      respond: () => {
        throw { code: "INTERNAL", message: "blob missing" };
      },
    });
    expect((await screen.findByRole("alert")).textContent).toContain("blob missing");
  });

  it("gives the runtime's reason when the capability is off, without reading", () => {
    const { params } = setup({
      tool: "bytes",
      capabilities: [{ kind: "hex_inspect", available: false, reason: "not a GBA image" }],
    });
    expect(screen.getByText(/not a GBA image/)).toBeTruthy();
    expect(params()).toHaveLength(0);
  });
});

describe("Changes", () => {
  const diff = (p: Params, start: number, next: number | null) => ({
    project_id: "p-1",
    from_rev: p.from_rev,
    to_rev: p.to_rev,
    hunks: [{ offset: start, base_bytes: [0x0a], new_bytes: [0x0e, 0x0f] }],
    total_hunks: 2,
    truncated: next !== null,
    next_offset: next,
  });

  it("says nothing has changed on an untouched game, without asking for a diff", () => {
    const { params } = setup({ tool: "changes", headRev: 0 });
    expect(screen.getByText(/Nothing has changed/)).toBeTruthy();
    expect(params()).toHaveLength(0);
  });

  it("compares the original with the latest revision, pages, and follows a new commit", async () => {
    const { params, show } = setup({
      tool: "changes",
      headRev: 2,
      respond: (_n, p) => (p.start_offset === 0 ? diff(p, 0x10, 0x400) : diff(p, 0x400, null)),
    });
    expect(await screen.findByText("0x00000010")).toBeTruthy();
    expect(screen.getByText("0A")).toBeTruthy();
    expect(screen.getByText("0E 0F")).toBeTruthy();
    expect(params()[0]).toMatchObject({ from_rev: 0, to_rev: 2, start_offset: 0 });

    fireEvent.click(button("Next changes"));
    expect(await screen.findByText("0x00000400")).toBeTruthy();
    expect(button("Next changes").hasAttribute("disabled")).toBe(true);
    fireEvent.click(button("Previous changes"));
    expect(await screen.findByText("0x00000010")).toBeTruthy();

    fireEvent.click(button("Next changes"));
    await screen.findByText("0x00000400");
    show("changes", 3);
    await waitFor(() =>
      expect(params().at(-1)).toMatchObject({ from_rev: 0, to_rev: 3, start_offset: 0 }),
    );
  });

  it("moves one page per answer when Next is pressed twice in a row", async () => {
    let finish = () => {};
    const { params } = setup({
      tool: "changes",
      headRev: 1,
      respond: (_n, p) =>
        p.start_offset === 0
          ? diff(p, 0x10, 0x400)
          : new Promise((resolve) => {
              finish = () => resolve(diff(p, 0x400, 0x800));
            }),
    });
    await screen.findByText("0x00000010");
    fireEvent.click(button("Next changes"));
    fireEvent.click(button("Next changes"));
    finish();
    await screen.findByText("0x00000400");
    fireEvent.click(button("Previous changes"));
    expect(await screen.findByText("0x00000010")).toBeTruthy();
    expect(params()).toHaveLength(3);
  });

  it("can step back from a page that fails to load", async () => {
    setup({
      tool: "changes",
      headRev: 1,
      respond: (_n, p) => {
        if (p.start_offset !== 0) throw { code: "INTERNAL", message: "blob missing" };
        return diff(p, 0x10, 0x400);
      },
    });
    await screen.findByText("0x00000010");
    fireEvent.click(button("Next changes"));
    expect((await screen.findByRole("alert")).textContent).toContain("blob missing");
    fireEvent.click(button("Previous changes"));
    expect(await screen.findByText("0x00000010")).toBeTruthy();
  });

  it("opens a change in Bytes, keeping the comparison", async () => {
    const { onOpenTool, params, show } = setup({
      tool: "changes",
      headRev: 1,
      respond: (name, p) => {
        if (name !== "rom_diff") return region(p);
        return p.start_offset === 0 ? diff(p, 0x10, 0x400) : diff(p, 0x7f8, null);
      },
    });
    await screen.findByText("0x00000010");
    fireEvent.click(button("Next changes"));
    fireEvent.click(await screen.findByRole("button", { name: /^Show 0x000007F8 in Bytes/ }));
    expect(onOpenTool).toHaveBeenCalledWith("bytes");
    show("bytes");
    expect(await screen.findByText("0x000007F0")).toBeTruthy();

    show("changes");
    expect(await screen.findByText("0x000007F8")).toBeTruthy();
    expect(params().at(-1)).toMatchObject({ start_offset: 0x400 });
  });
});

describe("a read that fails once", () => {
  it.each([
    ["bytes", "rom_read_region", (p: Params) => region(p)],
    [
      "changes",
      "rom_diff",
      () => ({
        hunks: [{ offset: 0, base_bytes: [1], new_bytes: [2] }],
        total_hunks: 1,
        next_offset: null,
      }),
    ],
  ] as const)("can be tried again from %s, keeping focus", async (tool, command, answer) => {
    let failed = false;
    setup({
      tool,
      headRev: 1,
      respond: (name, p) => {
        expect(name).toBe(command);
        if (failed) return answer(p);
        failed = true;
        throw { code: "INTERNAL", message: "disk busy" };
      },
    });
    const retry = await screen.findByRole("button", { name: "Try again" });
    retry.focus();
    fireEvent.click(retry);
    expect(await screen.findByText("0x00000000")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(document.querySelector("[data-tool-panel]:not([hidden])"));
  });
});

describe("Records", () => {
  it("keeps unsaved inspector edits while another tool is open", () => {
    const { show } = setup({ tool: "entities" });
    const field = () => screen.getByLabelText<HTMLInputElement>("Unsaved field");
    fireEvent.change(field(), { target: { value: "draft" } });
    show("bytes");
    show("entities");
    expect(field().value).toBe("draft");
  });
});

describe("Map", () => {
  it("returns to the chosen map and zoom after another tool was open", async () => {
    stubStageSize(400, 300);
    const { params, show } = setup({
      tool: "map",
      respond: (name, p) => {
        if (name === "rom_read_region") return region(p);
        if (name === "entity_get") {
          const record = { ...fakeMapRecord("lower"), id: p.entity_id };
          return { ...p, record, names: {}, limits: {} };
        }
        return {
          ...p,
          items: ["0:0", "0:1"].map((id) => ({ id, label: `Map ${id}` })),
          total: 2,
          truncated: false,
          next_offset: null,
        };
      },
    });
    const picker = await screen.findByRole<HTMLInputElement>("combobox", { name: /Map/ });
    await waitFor(() => expect(picker.value).toBe("Map 0:0"));
    picker.focus();
    fireEvent.input(picker, { target: { value: "0:1" }, inputType: "insertText" });
    const option = await screen.findByRole("option", { name: "Map 0:1" });
    fireEvent.pointerDown(option);
    fireEvent.click(option);
    await waitFor(() => expect(params().at(-1)).toMatchObject({ map_id: "0:1" }));
    expect(await screen.findByText(/ 2x/)).toBeTruthy();
    fireEvent.click(button("Zoom in"));
    expect(screen.getByText(/2.5x/)).toBeTruthy();

    show("bytes");
    await screen.findByText("0x00000000");
    show("map");
    expect(await screen.findByText(/2.5x/)).toBeTruthy();
    await waitFor(() =>
      expect(screen.getByRole<HTMLInputElement>("combobox", { name: /Map/ }).value).toBe("Map 0:1"),
    );
    expect(
      params()
        .filter((p) => p.entity_id)
        .at(-1),
    ).toMatchObject({ entity_id: "0:1" });
  });

  it("reads the map list once", async () => {
    const { count } = setup({
      tool: "map",
      respond: (name, p) => {
        if (name === "entity_get") return new Promise(() => {});
        const items = [{ id: "0:0", label: "Map 0:0" }];
        return { ...p, items, total: 1, truncated: false, next_offset: null };
      },
    });
    const picker = await screen.findByRole<HTMLInputElement>("combobox", { name: /Map/ });
    await waitFor(() => expect(picker.value).toBe("Map 0:0"));
    await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
    expect(count("entity_search")).toBe(1);
  });
});

describe("Version names", () => {
  it("come from one request for the version list, Changes and Checkpoints", async () => {
    const checkpoint = {
      id: "c",
      project_id: "p-1",
      rev: 1,
      label: "Fair fight",
      kind: "manual",
      summary: "",
      blob_sha256: "0",
      created_at: 1,
    };
    const { count, show } = setup({
      tool: "changes",
      headRev: 1,
      respond: (name, p) => {
        if (name === "revision_list") {
          return ["The original game", "Moss Guard: Level 8 to 21"].map((name, rev) => ({
            rev,
            name,
            name_by_agent: false,
          }));
        }
        if (name !== "checkpoint_list") return region({ ...p, offset: 0, len: 16 });
        const page = { total: 1, offset: 0, limit: 50, truncated: false, next_offset: null };
        return { project_id: "p-1", items: [checkpoint], ...page };
      },
    });
    const versions = within(screen.getByRole("region", { name: "Versions" }));
    expect(await versions.findByText("Moss Guard: Level 8 to 21")).toBeTruthy();
    expect(screen.getByRole("combobox", { name: /^To/ }).textContent).toContain("Moss Guard");
    show("checkpoints");
    const row = (await screen.findByText("Fair fight")).closest("li");
    expect(row?.textContent).toContain("Moss Guard: Level 8 to 21 v1");
    expect(count("revision_list")).toBe(1);
  });
});

describe("Going back", () => {
  const CHECKPOINTS = {
    ...{ project_id: "p-1", total: 1, offset: 0, limit: 50, truncated: false, next_offset: null },
    items: [
      {
        ...{ id: "c-1", project_id: "p-1", rev: 1, label: "Before", kind: "manual" },
        ...{ summary: "", blob_sha256: "ab".repeat(32), created_at: 1 },
      },
    ],
  };

  it.each([
    { tool: "changes", name: "Restore v1", sends: "changes_revert_propose", version: 1 },
    // A checkpoint's new version isn't told apart from any other.
    { tool: "checkpoints", name: "Restore Before", sends: "checkpoint_rewind", version: undefined },
  ] as const)("asks first in $tool, and says which version", async (row) => {
    const onBeforeRestore = vi.fn<ToolPanelsProps["onBeforeRestore"]>();
    const answers: Record<string, unknown> = {
      checkpoint_list: CHECKPOINTS,
      changes_revert_propose: { id: "back" },
    };
    const { count } = setup({
      tool: row.tool,
      headRev: 3,
      respond: (name) => answers[name] ?? { rev: 4 },
      onBeforeRestore,
    });
    fireEvent.click(await screen.findByRole("button", { name: row.name }));
    expect(onBeforeRestore.mock.calls.map(([, version]) => version)).toEqual([row.version]);
    expect(count(row.sends)).toBe(0);
    await act(async () => onBeforeRestore.mock.calls[0]?.[0]());
    await waitFor(() => expect(count(row.sends)).toBe(1));
  });
});
