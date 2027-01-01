// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { FieldDescriptor } from "../ipc/types";
import { EntityRefPicker } from "./EntityRefPicker";
import { RefSource } from "./RefSource";

beforeEach(() => void vi.useFakeTimers({ shouldAdvanceTime: true }));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const ROOM: FieldDescriptor = {
  name: "room",
  label: "Room",
  field_type: { kind: "entity_ref", target_schema: "rooms" },
  constraints: { min: null, max: null, readonly: false },
};
const ROOMS = [
  { id: "r-1", label: "Cellar" },
  { id: "r-2", label: "Attic" },
  { id: "r-3", label: "Cell Block" },
];

type Params = Readonly<Record<string, unknown>>;
const answerTo = (params: Params, items = ROOMS, total = items.length) => ({
  project_id: params.project_id,
  rev: params.rev,
  schema_id: params.schema_id,
  items,
  total,
  offset: 0,
  limit: params.limit,
  truncated: total > items.length,
  next_offset: total > items.length ? items.length : null,
});
const matching = (params: Params) => {
  const query = String(params.query).toLowerCase();
  return answerTo(
    params,
    ROOMS.filter(({ id, label }) => `${id} ${label}`.toLowerCase().includes(query)),
  );
};

function setup(respond: (params: Params) => unknown = matching) {
  const invokeCommand = vi.fn(async (_name: string, params: Params) => respond(params));
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand,
    subscribeStudioEvents: () => () => {},
  };
  const onChange = vi.fn();
  const ui = (over: { rev?: number; projectId?: string; target?: string; value?: string } = {}) => {
    const { rev = 3, projectId = "p1", target = "rooms", value = "" } = over;
    return (
      <RefSource client={client} projectId={projectId} rev={rev} refs={[]}>
        <EntityRefPicker
          field={{ ...ROOM, field_type: { kind: "entity_ref", target_schema: target } }}
          value={{ kind: "entity_ref", value }}
          readOnly={false}
          onChange={onChange}
        />
      </RefSource>
    );
  };
  const view = render(ui());
  const box = screen.getByRole("combobox", { name: "Room" });
  const type = (text: string) =>
    fireEvent.input(box, { target: { value: text }, inputType: "insertText" });
  const searches = () => invokeCommand.mock.calls.map(([, params]) => params.query);
  return { ...view, ui, box, type, onChange, invokeCommand, searches };
}
const settle = (ms = 300) => act(() => vi.advanceTimersByTimeAsync(ms));

describe("EntityRefPicker", () => {
  it("finds a record by name on the server and picks it with the keyboard alone", async () => {
    const { box, type, onChange, invokeCommand, searches } = setup();
    expect(invokeCommand).not.toHaveBeenCalled();
    act(() => box.focus());
    type("a");
    type("att");
    await settle();
    // Only what was typed last is asked for.
    expect(searches()).toEqual(["att"]);
    expect(invokeCommand).toHaveBeenCalledWith("entity_search", {
      project_id: "p1",
      schema_id: "rooms",
      query: "att",
      rev: 3,
      offset: 0,
      limit: 50,
    });
    expect(await screen.findByRole("option", { name: /Attic/ })).toBeTruthy();
    fireEvent.keyDown(box, { key: "ArrowDown" });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith({ kind: "entity_ref", value: "r-2" });
  });

  it("finds a record by its id too, as the server does", async () => {
    const { box, type } = setup();
    act(() => box.focus());
    type("r-3");
    await settle();
    expect(await screen.findByRole("option", { name: /Cell Block/ })).toBeTruthy();
  });

  it("doesn't pick the only match on screen while the server is still looking", async () => {
    const { box, type, onChange } = setup();
    act(() => box.focus());
    type("cellar");
    await settle();
    type("cell");
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onChange).not.toHaveBeenCalled();
    await settle();
    expect(await screen.findAllByRole("option")).toHaveLength(2);
  });

  it.each([
    ["the text", {}],
    ["the version", { rev: 4 }],
    ["the project", { projectId: "p2" }],
    ["the kind of record", { target: "yards" }],
  ])("drops an answer that comes after %s changed", async (_, over) => {
    const late: (() => void)[] = [];
    const { box, type, ui, rerender } = setup((params) =>
      late.length === 0
        ? new Promise((resolve) =>
            late.push(() => resolve(answerTo(params, [{ id: "old", label: "Old attic" }]))),
          )
        : answerTo(params, [{ id: "new", label: "New attic" }]),
    );
    act(() => box.focus());
    type("attic");
    await settle();
    expect(late).toHaveLength(1);
    rerender(ui(over));
    if (Object.keys(over).length === 0) type("atti");
    await settle();
    expect(await screen.findByRole("option", { name: /New attic/ })).toBeTruthy();
    await act(async () => late[0]?.());
    await settle();
    expect(screen.queryByRole("option", { name: /Old attic/ })).toBeNull();
  });

  it.each([
    ["the version", { rev: 4 }],
    ["the project", { projectId: "p2" }],
    ["the kind of record", { target: "yards" }],
  ])("takes its list away at once when %s changes", async (_, over) => {
    let isAnswering = true;
    const { box, type, ui, rerender } = setup((params) =>
      isAnswering ? matching(params) : new Promise(() => {}),
    );
    act(() => box.focus());
    type("att");
    await settle();
    expect(await screen.findByRole("option", { name: /Attic/ })).toBeTruthy();
    isAnswering = false;
    rerender(ui(over));
    expect(screen.queryByRole("option", { name: /Attic/ })).toBeNull();
  });

  describe("while the name of the current link is on its way", () => {
    /** `unnamed` is what the box shows until `name` lets the name come. */
    const waiting = async () => {
      const held: (() => void)[] = [];
      const respond = vi.fn(async (_: string, params: Params) =>
        params.limit === 100
          ? new Promise((resolve) => held.push(() => resolve(matching(params))))
          : matching(params),
      );
      const client = { mode: "tauri", invokeCommand: respond } as unknown as StudioClient;
      const ui = (id: string, rev = 3) => (
        <RefSource client={client} projectId="p1" rev={rev} refs={[{ schema_id: "rooms", id }]}>
          <EntityRefPicker
            field={ROOM}
            value={{ kind: "entity_ref", value: id }}
            readOnly={false}
            onChange={() => {}}
          />
        </RefSource>
      );
      const { rerender } = render(ui("r-1"));
      const box = screen.getByRole<HTMLInputElement>("combobox", { name: "Room" });
      const unnamed = box.value;
      expect(["", "Cellar"]).not.toContain(unnamed);
      act(() => box.focus());
      const type = (text: string) =>
        fireEvent.input(box, { target: { value: text }, inputType: "insertText" });
      const name = () =>
        act(async () => {
          for (const tell of held) tell();
        });
      return {
        box,
        unnamed,
        type,
        name,
        link: (id: string, rev?: number) => rerender(ui(id, rev)),
      };
    };

    it("keeps what was typed when it comes, and what that finds", async () => {
      const { box, type, name } = await waiting();
      type("att");
      await name();
      expect(box.value).toBe("att");
      await settle();
      expect(await screen.findByRole("option", { name: /Attic/ })).toBeTruthy();
      expect(box.value).toBe("att");
      act(() => box.blur());
      expect(box.value).toBe("Cellar");
    });

    it("shows it when nothing is typed, or no longer", async () => {
      const { box, unnamed, type, name } = await waiting();
      type(`${unnamed}2`);
      type(unnamed);
      await name();
      expect(box.value).toBe("Cellar");
    });

    it("is ready to be typed over again after each version", async () => {
      const { box, unnamed, name, link } = await waiting();
      const selected = () => box.value.slice(box.selectionStart ?? 0, box.selectionEnd ?? 0);
      expect(selected()).toBe(unnamed);
      await name();
      expect(selected()).toBe("Cellar");
      link("r-1", 4);
      expect(selected()).toBe(unnamed);
      await name();
      expect(selected()).toBe("Cellar");
    });

    it("drops what was typed once another record is linked", async () => {
      const { box, type, name, link } = await waiting();
      type("att");
      link("r-3");
      expect(["", "att", "Cellar"]).not.toContain(box.value);
      await name();
      expect(box.value).toBe("Cell Block");
    });
  });

  it("refuses an answer about another version, and asks nothing once it is gone", async () => {
    const { box, type, unmount, searches } = setup((params) => ({ ...answerTo(params), rev: 99 }));
    act(() => box.focus());
    type("attic");
    await settle();
    expect(screen.queryByRole("option")).toBeNull();
    expect(await screen.findByText(/can't be read/)).toBeTruthy();
    type("cellar");
    unmount();
    await settle();
    expect(searches()).toEqual(["attic"]);
  });

  it("shows ids only for records that share a name", async () => {
    const twins = [...ROOMS, { id: "r-4", label: "Attic" }];
    const { box, type } = setup((params) => answerTo(params, twins));
    act(() => box.focus());
    type("t");
    await settle();
    const options = await screen.findAllByRole("option");
    expect(options.map(({ textContent }) => textContent)).toEqual(["✓Attic — r-2", "✓Attic — r-4"]);
    type("c");
    await settle();
    expect(await screen.findByRole("option", { name: "Cellar" })).toBeTruthy();
  });

  it("says when there are more than it lists", async () => {
    const { box, type } = setup((params) => answerTo(params, ROOMS, 312));
    act(() => box.focus());
    type("c");
    await settle();
    expect(await screen.findByText("Showing 3 of 312. Type more to narrow it.")).toBeTruthy();
  });

  it("shows what is linked, and keeps it when the search is cleared", async () => {
    const { box, ui, rerender, type, onChange } = setup();
    rerender(ui({ value: "r-1" }));
    await waitFor(() => expect((box as HTMLInputElement).value).toBe("Record with no known name"));
    act(() => box.focus());
    type("");
    fireEvent.blur(box);
    expect((box as HTMLInputElement).value).toBe("Record with no known name");
    expect(onChange).not.toHaveBeenCalled();
  });
});

describe("RefSource", () => {
  it.each([
    ["version", { rev: 4, projectId: "p1" }],
    ["project", { rev: 3, projectId: "p2" }],
  ])("forgets the names once the %s changes, as an id can mean another", async (_, over) => {
    let isAnswering = true;
    const invokeCommand = vi.fn(async (_: string, params: Params) =>
      isAnswering ? matching(params) : new Promise(() => {}),
    );
    const client = { mode: "tauri", invokeCommand } as unknown as StudioClient;
    const at = (p: { rev: number; projectId: string }) => (
      <RefSource {...p} client={client} refs={[{ schema_id: "rooms", id: "r-1" }]}>
        <EntityRefPicker
          field={ROOM}
          value={{ kind: "entity_ref", value: "r-1" }}
          readOnly={false}
          onChange={() => {}}
        />
      </RefSource>
    );
    const { rerender } = render(at({ rev: 3, projectId: "p1" }));
    const box = screen.getByRole("combobox") as HTMLInputElement;
    await waitFor(() => expect(box.value).toBe("Cellar"));
    isAnswering = false;
    rerender(at(over));
    expect(box.value).toBe("Record with no known name");
  });

  it("names a linked record from the list of its kind", async () => {
    const invokeCommand = vi.fn(async (_: string, params: Params) => matching(params));
    const client = { mode: "tauri", invokeCommand } as unknown as StudioClient;
    render(
      <RefSource client={client} projectId="p1" rev={3} refs={[{ schema_id: "rooms", id: "r-1" }]}>
        <EntityRefPicker
          field={ROOM}
          value={{ kind: "entity_ref", value: "r-1" }}
          readOnly={false}
          onChange={() => {}}
        />
      </RefSource>,
    );
    await waitFor(() =>
      expect((screen.getByRole("combobox") as HTMLInputElement).value).toMatch(/^Cellar/),
    );
  });
});
