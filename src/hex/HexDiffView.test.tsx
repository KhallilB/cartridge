// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { CapabilityDescriptor } from "../ipc/contracts";
import { MapViewer } from "../map/MapViewer";
import { HexDiffView, type WorkspaceTab } from "./HexDiffView";

afterEach(cleanup);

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
  tab: WorkspaceTab;
  headRev?: number;
  romSize?: number;
  capabilities?: readonly CapabilityDescriptor[];
  respond?: (name: string, params: Params) => unknown;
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
  const onTabChange = vi.fn();
  const view = (tab: WorkspaceTab, headRev = options.headRev ?? 0) => (
    <HexDiffView
      client={client}
      projectId="p-1"
      headRev={headRev}
      romSize={options.romSize ?? 2500}
      capabilities={options.capabilities ?? CAPABILITIES}
      schemas={[]}
      onOpenEntity={() => {}}
      tab={tab}
      onTabChange={onTabChange}
      inspector={<input aria-label="Unsaved field" />}
      map={(mapView, onViewChange) => (
        <MapViewer
          client={client}
          projectId="p-1"
          headRev={headRev}
          view={mapView}
          onViewChange={onViewChange}
          onSelectLinkedEntity={() => {}}
        />
      )}
    />
  );
  const { rerender } = render(view(options.tab));
  const show = (tab: WorkspaceTab, headRev?: number) => rerender(view(tab, headRev));
  const params = () => invokeCommand.mock.calls.map(([, p]) => p);
  return { onTabChange, show, params };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });

describe("Bytes tab", () => {
  it("pages through the ROM in bounded reads and stops at its end", async () => {
    const { params } = setup({ tab: "bytes", headRev: 4 });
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
    const { params } = setup({ tab: "bytes" });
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
      tab: "bytes",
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
      tab: "bytes",
      headRev: 4,
      respond: (_name, p) => (p.rev === 4 ? region(p) : new Promise(() => {})),
    });
    expect(await screen.findByText(/^v4, 1024 bytes/)).toBeTruthy();
    show("bytes", 5);
    expect(screen.getByText(/^v4, 1024 bytes/)).toBeTruthy();
  });

  it("shows why bytes can't be read", async () => {
    setup({
      tab: "bytes",
      respond: () => {
        throw { code: "INTERNAL", message: "blob missing" };
      },
    });
    expect((await screen.findByRole("alert")).textContent).toContain("blob missing");
  });

  it("gives the runtime's reason when the capability is off, without reading", () => {
    const { params } = setup({
      tab: "bytes",
      capabilities: [{ kind: "hex_inspect", available: false, reason: "not a GBA image" }],
    });
    expect(screen.getByText(/not a GBA image/)).toBeTruthy();
    expect(params()).toHaveLength(0);
  });
});

describe("Changes tab", () => {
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
    const { params } = setup({ tab: "changes", headRev: 0 });
    expect(screen.getByText(/Nothing has changed/)).toBeTruthy();
    expect(params()).toHaveLength(0);
  });

  it("compares the original with the latest revision, pages, and follows a new commit", async () => {
    const { params, show } = setup({
      tab: "changes",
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
      tab: "changes",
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
      tab: "changes",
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

  it("opens a change in Bytes, moving focus there and keeping the comparison", async () => {
    const { onTabChange, params, show } = setup({
      tab: "changes",
      headRev: 1,
      respond: (name, p) => {
        if (name !== "rom_diff") return region(p);
        return p.start_offset === 0 ? diff(p, 0x10, 0x400) : diff(p, 0x7f8, null);
      },
    });
    await screen.findByText("0x00000010");
    fireEvent.click(button("Next changes"));
    fireEvent.click(await screen.findByRole("button", { name: /^Show 0x000007F8 in Bytes/ }));
    expect(onTabChange).toHaveBeenCalledWith("bytes");
    show("bytes");
    expect(await screen.findByText("0x000007F0")).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Bytes" }));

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
  ] as const)("can be tried again from the %s tab, keeping focus", async (tab, command, answer) => {
    let failed = false;
    setup({
      tab,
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
    expect(document.activeElement).toBe(screen.getByRole("tabpanel"));
  });
});

describe("Inspector tab", () => {
  it("keeps unsaved inspector edits while another tab is open", () => {
    const { show } = setup({ tab: "inspector" });
    const field = () => screen.getByLabelText<HTMLInputElement>("Unsaved field");
    fireEvent.change(field(), { target: { value: "draft" } });
    show("bytes");
    show("inspector");
    expect(field().value).toBe("draft");
  });
});

describe("Map tab", () => {
  it("returns to the chosen map and zoom after another tab was open", async () => {
    const { params, show } = setup({
      tab: "map",
      respond: (name, p) => {
        if (name === "rom_read_region") return region(p);
        if (name === "entity_get") return new Promise(() => {});
        return {
          ...p,
          items: ["0:0", "0:1"].map((id) => ({ id, label: `Map ${id}` })),
          total: 2,
          truncated: false,
          next_offset: null,
        };
      },
    });
    const picker = await screen.findByRole("combobox", { name: /Map/ });
    await waitFor(() => expect(picker.textContent).toContain("Map 0:0"));
    fireEvent.click(picker);
    const option = await screen.findByRole("option", { name: "Map 0:1" });
    fireEvent.pointerDown(option);
    fireEvent.click(option);
    await waitFor(() => expect(params().at(-1)).toMatchObject({ entity_id: "0:1" }));
    fireEvent.click(button("Zoom in"));
    expect(screen.getByText(/3x/)).toBeTruthy();

    show("bytes");
    await screen.findByText("0x00000000");
    show("map");
    expect(screen.getByText(/3x/)).toBeTruthy();
    await waitFor(() =>
      expect(screen.getByRole("combobox", { name: /Map/ }).textContent).toContain("Map 0:1"),
    );
    expect(
      params()
        .filter((p) => p.entity_id)
        .at(-1),
    ).toMatchObject({ entity_id: "0:1" });
  });
});
