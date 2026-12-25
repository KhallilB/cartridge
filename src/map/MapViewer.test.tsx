// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import { formatVersionLabel } from "../ui/versionLabel";
import { MapViewer as ControlledMapViewer, type MapViewerProps } from "./MapViewer";
import { METATILE_PX } from "./mapModel";
import { createMapStore } from "./mapStore";

afterEach(cleanup);

function MapViewer(props: Omit<MapViewerProps, "store">) {
  const [store] = useState(createMapStore);
  return <ControlledMapViewer {...props} store={store} />;
}

function makeMapPayload(rev: number) {
  const tile = new Array<number>(32).fill(0x11);
  const meta = [1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  const pal = new Array<number>(64).fill(0);
  pal[4] = 40;
  pal[5] = 120;
  pal[6] = 200;
  pal[7] = 255;
  return {
    project_id: "p-1",
    rev,
    record: {
      schema_id: "maps",
      id: "0:0",
      fields: {
        bank: { kind: "u8", value: 0 },
        map_index: { kind: "u8", value: 0 },
        width: { kind: "u32", value: 4 },
        height: { kind: "u32", value: 3 },
        metatile_grid: { kind: "bytes", value: new Array<number>(4 * 3 * 2).fill(0) },
        primary_tiles: { kind: "bytes", value: [...new Array<number>(32).fill(0), ...tile] },
        secondary_tiles: { kind: "bytes", value: [] },
        primary_metatiles: { kind: "bytes", value: meta },
        secondary_metatiles: { kind: "bytes", value: [] },
        palettes_rgba: { kind: "bytes", value: pal },
        object_event_count: { kind: "u8", value: 2 },
      },
    },
  };
}

function makeEventPayload(
  rev: number,
  id: string,
  localId: number,
  x: number,
  y: number,
  tid: string,
) {
  return {
    project_id: "p-1",
    rev,
    record: {
      schema_id: "map_events",
      id,
      fields: {
        map_id: { kind: "text", value: "0:0" },
        bank: { kind: "u8", value: 0 },
        map_index: { kind: "u8", value: 0 },
        local_id: { kind: "u8", value: localId },
        graphics_id: { kind: "u8", value: 5 },
        x: { kind: "u16", value: x },
        y: { kind: "u16", value: y },
        trainer_type: { kind: "u16", value: tid ? 1 : 0 },
        trainer_range: { kind: "u16", value: tid ? 3 : 0 },
        script_ptr: { kind: "pointer", value: tid ? 0x08100040 : 0x08100010 },
        script_offset: { kind: "u32", value: tid ? 0x00100040 : 0x00100010 },
        ...(tid ? { linked_trainer: { kind: "entity_ref", value: tid } } : {}),
      },
    },
  };
}

function batchOf(rev: number, payloads: readonly { readonly record: unknown }[]) {
  return { project_id: "p-1", rev, records: payloads.map((p) => p.record) };
}

function makeClient(getRevTid: (rev: number) => string, multiPageMaps = false) {
  const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
    const rev = Number(params.rev ?? 0);
    if (name === "entity_search" && params.schema_id === "maps") {
      if (multiPageMaps && params.offset === 0) {
        return {
          project_id: "p-1",
          rev,
          schema_id: "maps",
          items: [{ id: "0:0", label: "Map 0:0" }],
          total: 2,
          offset: 0,
          limit: 50,
          truncated: true,
          next_offset: 1,
        };
      }
      if (multiPageMaps && params.offset === 1) {
        return {
          project_id: "p-1",
          rev,
          schema_id: "maps",
          items: [{ id: "0:1", label: "Map 0:1" }],
          total: 2,
          offset: 1,
          limit: 50,
          truncated: false,
          next_offset: null,
        };
      }
      return {
        project_id: "p-1",
        rev,
        schema_id: "maps",
        items: [{ id: "0:0", label: "Map 0:0" }],
        total: 1,
        offset: 0,
        limit: 50,
        truncated: false,
        next_offset: null,
      };
    }
    if (name === "entity_search" && params.schema_id === "map_events") {
      return {
        project_id: "p-1",
        rev,
        schema_id: "map_events",
        items: [
          { id: "0:0:0", label: "Person 1, Map 0:0" },
          { id: "0:0:1", label: "Person 2, Map 0:0" },
        ],
        total: 2,
        offset: 0,
        limit: 50,
        truncated: false,
        next_offset: null,
      };
    }
    if (name === "entity_get" && params.schema_id === "maps") {
      return makeMapPayload(rev);
    }
    if (name === "entity_get_batch" && params.schema_id === "map_events") {
      return batchOf(rev, [
        makeEventPayload(rev, "0:0:0", 1, 1, 1, getRevTid(rev)),
        makeEventPayload(rev, "0:0:1", 2, 2, 1, ""),
      ]);
    }
    throw { code: "UNKNOWN_COMMAND", message: `unexpected ${name}` };
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  return { client, invokeCommand };
}

const SCHEMAS = [
  {
    id: "map_events",
    label: "Events",
    fields: [
      {
        name: "linked_trainer",
        label: "Linked Trainer",
        field_type: { kind: "entity_ref", target_schema: "trainers" },
        constraints: { min: null, max: null, readonly: true },
      },
    ],
  },
  { id: "trainers", label: "Rivals", fields: [] },
] as const;

describe("MapViewer", () => {
  it("renders a pixelated Canvas 2D map with integer zoom scaling (AC-001)", async () => {
    const { client } = makeClient(() => "12");
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={vi.fn()}
      />,
    );

    const canvas = (await screen.findByLabelText(/Map 0:0/)) as HTMLCanvasElement;
    expect(canvas.tagName).toBe("CANVAS");
    expect(canvas.className).toContain("crt-map-canvas");
    expect(canvas.width).toBe(4 * METATILE_PX * 2);
    expect(canvas.height).toBe(3 * METATILE_PX * 2);

    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    expect(canvas.width).toBe(4 * METATILE_PX * 3);
    expect(canvas.height).toBe(3 * METATILE_PX * 3);
  });

  it("cross-links clicked NPC event on canvas and keyboard list using runtime schema label (AC-002)", async () => {
    const onSelectLinkedEntity = vi.fn();
    const { client } = makeClient(() => "42");
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={onSelectLinkedEntity}
      />,
    );

    const canvas = (await screen.findByLabelText(/Map 0:0/)) as HTMLCanvasElement;
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: canvas.width,
      bottom: canvas.height,
      width: canvas.width,
      height: canvas.height,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    // ArrowDown on canvas selects NPC #1 without immediately navigating away from the Map tab.
    fireEvent.keyDown(canvas, { key: "ArrowDown" });
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();
    expect(await screen.findByText(/0x00100040/)).toBeTruthy();

    // Clicking the canvas marker also updates selection without auto-navigating.
    fireEvent.click(canvas, { clientX: 1 * METATILE_PX * 2 + 4, clientY: 1 * METATILE_PX * 2 + 4 });
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();

    // Only the button for it opens the linked record.
    fireEvent.click(screen.getByRole("button", { name: "Open linked record" }));
    expect(onSelectLinkedEntity).toHaveBeenCalledExactlyOnceWith({
      schemaId: "trainers",
      entityId: "42",
      label: "Rivals 42",
    });

    // Navigate event list with ArrowDown to focus NPC #2 (no trainer link), then activate it.
    const list = screen.getByRole("list", { name: "Map events" });
    fireEvent.keyDown(list, { key: "ArrowDown" });
    fireEvent.click(screen.getByRole("button", { name: /NPC #2/ }));
    expect(await screen.findByText(/0x00100010/)).toBeTruthy();
  });

  it("keeps the map open when someone is picked from the list", async () => {
    const onSelectLinkedEntity = vi.fn();
    const { client } = makeClient(() => "42");
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={onSelectLinkedEntity}
      />,
    );
    const person = await screen.findByRole("button", { name: /NPC #1/ });
    fireEvent.click(person);
    expect(person.getAttribute("aria-pressed")).toBe("true");
    expect(onSelectLinkedEntity).not.toHaveBeenCalled();
    expect(screen.getByLabelText(/Map 0:0/)).toBeTruthy();
  });

  it("keeps the pick when a newer version loads, and after the panel was closed", async () => {
    const { client } = makeClient((rev) => (rev === 0 ? "12" : "99"));
    const store = createMapStore();
    const viewer = (headRev: number) => (
      <ControlledMapViewer
        client={client}
        projectId="p-1"
        headRev={headRev}
        schemas={SCHEMAS}
        store={store}
        onSelectLinkedEntity={vi.fn()}
      />
    );
    const person = () => screen.findByRole("button", { name: /NPC #1/ });
    const { rerender, unmount } = render(viewer(0));
    fireEvent.click(await person());
    rerender(viewer(1));
    expect(await screen.findByText("Rivals 99")).toBeTruthy();
    expect((await person()).getAttribute("aria-pressed")).toBe("true");
    unmount();
    render(viewer(1));
    expect((await person()).getAttribute("aria-pressed")).toBe("true");
  });

  it("finds a map by its name", async () => {
    const { client: usual } = makeClient(() => "");
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name !== "entity_search" || params.schema_id !== "maps")
        return usual.invokeCommand(name, params);
      const names = ["Lower Stair", "Hold", "Upper Stair"];
      const items = names.map((label, i) => ({ id: `0:${i}`, label }));
      const page = { offset: 0, limit: 100, total: 3, truncated: false, next_offset: null };
      return { project_id: "p-1", rev: 0, schema_id: "maps", items, ...page };
    });
    const client = { ...usual, invokeCommand };
    render(
      <MapViewer client={client} projectId="p-1" headRev={0} onSelectLinkedEntity={vi.fn()} />,
    );
    const chooser = await screen.findByRole<HTMLInputElement>("combobox", { name: "Map" });
    await waitFor(() => expect(chooser.value).toBe("Lower Stair"));
    chooser.focus();
    fireEvent.input(chooser, { target: { value: "hold" }, inputType: "insertText" });
    const option = await screen.findByRole("option", { name: "Hold" });
    expect(screen.getAllByRole("option")).toHaveLength(1);
    fireEvent.pointerDown(option);
    fireEvent.click(option);
    await waitFor(() => expect(chooser.value).toBe("Hold"));
    expect(invokeCommand.mock.calls.some(([, p]) => p.entity_id === "0:1")).toBe(true);
  });

  it("refreshes map and event data live when headRev advances (AC-003)", async () => {
    const onSelectLinkedEntity = vi.fn();
    const { client, invokeCommand } = makeClient((rev) => (rev === 0 ? "12" : "99"));
    const { rerender } = render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={onSelectLinkedEntity}
      />,
    );

    await screen.findByLabelText(/Map 0:0/);
    const callsAtRev0 = invokeCommand.mock.calls.length;

    rerender(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={1}
        schemas={SCHEMAS}
        onSelectLinkedEntity={onSelectLinkedEntity}
      />,
    );

    await waitFor(() => expect(invokeCommand.mock.calls.length).toBeGreaterThan(callsAtRev0));
    expect(await screen.findByText(/Rivals 99/)).toBeTruthy();
  });

  it("paginates map picker searches and renders a kbui list instead of a native select", async () => {
    const { client, invokeCommand } = makeClient(() => "12", true);
    const { container } = render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={vi.fn()}
      />,
    );

    await screen.findByLabelText(/Map 0:0/);
    expect(
      invokeCommand.mock.calls.some(
        ([name, p]) => name === "entity_search" && p.schema_id === "maps" && p.offset === 1,
      ),
    ).toBe(true);
    expect(container.querySelector("select")).toBeNull();
  });

  it("skips map_events search when map_events schema is unavailable", async () => {
    const { client, invokeCommand } = makeClient(() => "12");
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={[{ id: "maps", label: "Maps", fields: [] }]}
        onSelectLinkedEntity={vi.fn()}
      />,
    );

    expect(await screen.findByLabelText(/Map 0:0 \(4x3, 0 events\)/)).toBeTruthy();
    expect(
      invokeCommand.mock.calls.some(
        ([name, p]) => name === "entity_search" && p.schema_id === "map_events",
      ),
    ).toBe(false);
  });

  it("shows loading when switching maps and keeps toolbar mounted after load failure", async () => {
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_search" && params.schema_id === "maps") {
        return {
          project_id: "p-1",
          rev: 0,
          schema_id: "maps",
          items: [
            { id: "0:0", label: "Map 0:0" },
            { id: "0:1", label: "Map 0:1" },
          ],
          total: 2,
          offset: 0,
          limit: 50,
          truncated: false,
          next_offset: null,
        };
      }
      if (name === "entity_get" && params.schema_id === "maps" && params.entity_id === "0:0") {
        throw { code: "CODEC", message: "corrupt map" };
      }
      return new Promise(() => {});
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={[{ id: "maps", label: "Maps", fields: [] }]}
        onSelectLinkedEntity={vi.fn()}
      />,
    );

    expect((await screen.findByRole("alert")).textContent).toContain("corrupt map");
    expect(screen.getByRole("combobox", { name: /Map/i })).toBeTruthy();
  });

  it("shows a map-list failure instead of loading forever when no map is remembered", async () => {
    const invokeCommand = vi.fn(async () => {
      throw { code: "IO", message: "list unavailable" };
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };
    render(
      <MapViewer client={client} projectId="p-1" headRev={0} onSelectLinkedEntity={vi.fn()} />,
    );

    expect((await screen.findByRole("alert")).textContent).toContain("list unavailable");
    expect(screen.queryByText("Loading map…")).toBeNull();
  });

  it("keeps a map-list failure visible after the remembered map loads", async () => {
    let finishMap = () => {};
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_search" && params.schema_id === "maps") {
        throw { code: "IO", message: "list unavailable" };
      }
      if (name === "entity_get" && params.schema_id === "maps") {
        return new Promise((resolve) => {
          finishMap = () => resolve(makeMapPayload(0));
        });
      }
      return new Promise(() => {});
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };
    const store = createMapStore();
    store.dispatch({ type: "openMap", mapId: "0:0" });
    render(
      <ControlledMapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={[{ id: "maps", label: "Maps", fields: [] }]}
        onSelectLinkedEntity={vi.fn()}
        store={store}
      />,
    );

    expect((await screen.findByRole("alert")).textContent).toContain("list unavailable");
    finishMap();
    await screen.findByLabelText(/Map 0:0/);
    expect(screen.getByRole("alert").textContent).toContain("list unavailable");
  });

  it("advances arrow navigation from the currently focused event button", async () => {
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_search" && params.schema_id === "maps") {
        return {
          project_id: "p-1",
          rev: 0,
          schema_id: "maps",
          items: [{ id: "0:0", label: "Map 0:0" }],
          total: 1,
          offset: 0,
          limit: 50,
          truncated: false,
          next_offset: null,
        };
      }
      if (name === "entity_search" && params.schema_id === "map_events") {
        return {
          project_id: "p-1",
          rev: 0,
          schema_id: "map_events",
          items: [
            { id: "0:0:0", label: "NPC #1" },
            { id: "0:0:1", label: "NPC #2" },
            { id: "0:0:2", label: "NPC #3" },
          ],
          total: 3,
          offset: 0,
          limit: 100,
          truncated: false,
          next_offset: null,
        };
      }
      if (name === "entity_get" && params.schema_id === "maps") return makeMapPayload(0);
      const ids = params.entity_ids as readonly string[];
      return batchOf(
        0,
        ids.map((id, i) => makeEventPayload(0, id, i + 1, i, 0, "")),
      );
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={vi.fn()}
      />,
    );

    const npc2 = await screen.findByRole("button", { name: /NPC #2/ });
    const npc3 = screen.getByRole("button", { name: /NPC #3/ });
    npc2.focus();
    fireEvent.keyDown(npc2, { key: "ArrowDown" });
    expect(document.activeElement).toBe(npc3);
    expect(npc3.getAttribute("aria-pressed")).toBe("true");
    expect(npc2.getAttribute("aria-pressed")).toBe("false");
  });

  it("clears the pick on the first Escape in the list and lets the next one through", async () => {
    render(
      <MapViewer
        client={makeClient(() => "").client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={vi.fn()}
      />,
    );
    const person = await screen.findByRole("button", { name: /NPC #1/ });
    fireEvent.click(person);
    // Used here, so it must not also close the panel.
    expect(fireEvent.keyDown(person, { key: "Escape" })).toBe(false);
    expect(person.getAttribute("aria-pressed")).toBe("false");
    expect(fireEvent.keyDown(person, { key: "Escape" })).toBe(true);
  });

  it("lets Escape through when the picked person is gone, and picks them again once back", async () => {
    const { client: usual } = makeClient(() => "");
    const invokeCommand = async (name: string, params: Record<string, unknown>) => {
      const reply = await usual.invokeCommand(name, params);
      if (name !== "entity_get_batch" || params.rev !== 1) return reply;
      return batchOf(1, [makeEventPayload(1, "0:0:1", 2, 2, 1, "")]);
    };
    const client = { ...usual, invokeCommand };
    const store = createMapStore();
    const viewer = (headRev: number) => (
      <ControlledMapViewer
        client={client}
        projectId="p-1"
        headRev={headRev}
        schemas={SCHEMAS}
        store={store}
        onSelectLinkedEntity={vi.fn()}
      />
    );
    const { rerender } = render(viewer(0));
    fireEvent.click(await screen.findByRole("button", { name: /NPC #1/ }));
    rerender(viewer(1));
    await waitFor(() => expect(screen.queryByRole("button", { name: /NPC #1/ })).toBeNull());
    for (const place of [
      screen.getByLabelText(/Map 0:0/),
      screen.getByRole("button", { name: /NPC #2/ }),
    ])
      expect(fireEvent.keyDown(place, { key: "Escape" })).toBe(true);
    rerender(viewer(2));
    const back = await screen.findByRole("button", { name: /NPC #1/ });
    expect(back.getAttribute("aria-pressed")).toBe("true");
  });

  it("says when a version has no maps, and forgets the old map and pick", async () => {
    const { client: usual } = makeClient(() => "");
    const invokeCommand = async (name: string, params: Record<string, unknown>) => {
      const reply = await usual.invokeCommand(name, params);
      const isEmpty = params.schema_id === "maps" && name === "entity_search" && params.rev === 1;
      return isEmpty ? { ...(reply as object), items: [], total: 0 } : reply;
    };
    const client = { ...usual, invokeCommand };
    const store = createMapStore();
    const viewer = (headRev: number) => (
      <ControlledMapViewer
        client={client}
        projectId="p-1"
        headRev={headRev}
        schemas={SCHEMAS}
        store={store}
        onSelectLinkedEntity={vi.fn()}
      />
    );
    const { rerender } = render(viewer(0));
    fireEvent.click(await screen.findByRole("button", { name: /NPC #1/ }));
    rerender(viewer(1));
    expect(await screen.findByText("This version has no maps.")).toBeTruthy();
    expect(store.getSnapshot()).toMatchObject({ mapId: null, pick: null });
    expect(screen.queryByText("Loading map…")).toBeNull();
    expect(screen.queryByLabelText(/^Map 0:0/)).toBeNull();
    expect(screen.getByText(/2x/).textContent).toContain(formatVersionLabel(1));
    rerender(viewer(2));
    expect(await screen.findByLabelText(/Map 0:0/)).toBeTruthy();
  });

  it("stops loading a map once the user has switched to another", async () => {
    let finishFirst = () => {};
    const invokeCommand = vi.fn(async (name: string, params: Record<string, unknown>) => {
      if (name === "entity_search" && params.schema_id === "maps") {
        return {
          project_id: "p-1",
          rev: 0,
          schema_id: "maps",
          items: ["0:0", "0:1"].map((id) => ({ id, label: `Map ${id}` })),
          total: 2,
          offset: 0,
          limit: 50,
          truncated: false,
          next_offset: null,
        };
      }
      if (name === "entity_get" && params.entity_id === "0:0") {
        return new Promise((resolve) => {
          finishFirst = () => resolve(makeMapPayload(0));
        });
      }
      return new Promise(() => {});
    });
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      invokeCommand,
      subscribeStudioEvents: () => () => {},
    };
    render(
      <MapViewer
        client={client}
        projectId="p-1"
        headRev={0}
        schemas={SCHEMAS}
        onSelectLinkedEntity={vi.fn()}
      />,
    );
    const asked = (id: string) =>
      invokeCommand.mock.calls.some(([, p]) => p.entity_id === id || p.query === `${id}:`);
    await waitFor(() => expect(asked("0:0")).toBe(true));

    const chooser = screen.getByRole("combobox", { name: /Map/ });
    chooser.focus();
    fireEvent.input(chooser, { target: { value: "0:1" }, inputType: "insertText" });
    const option = await screen.findByRole("option", { name: "Map 0:1" });
    fireEvent.pointerDown(option);
    fireEvent.click(option);
    await waitFor(() => expect(asked("0:1")).toBe(true));

    finishFirst();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(invokeCommand.mock.calls.some(([, p]) => p.schema_id === "map_events")).toBe(false);
  });
});
