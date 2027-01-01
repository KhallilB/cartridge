// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { CheckpointRecord, StudioEvent } from "../ipc/types";
import { placeInList, stubMotion, stubPlaces } from "../testing/fakeMotion";
import { CheckpointsPanel } from "./CheckpointsPanel";

afterEach(cleanup);

const saved = (id: string, rev: number, label: string): CheckpointRecord => ({
  id,
  project_id: "p",
  rev,
  label,
  kind: "manual",
  summary: "",
  blob_sha256: "sha",
  created_at: 1,
});

const NAMES = new Map([
  [1, { rev: 1, name: "The tide comes in sooner", byAgent: true }],
  [3, { rev: 3, name: "Pier Ada: Level 12 to 21", byAgent: false }],
]);

function setup(options: { fail?: string; ask?: boolean; older?: number; rewind?: unknown } = {}) {
  const older = Array.from({ length: options.older ?? 0 }, (_, i) =>
    saved(`old-${i}`, 0, `Old ${i}`),
  );
  const items = [saved("chk-1", 1, "Before the boss"), ...older];
  const calls: [string, Record<string, unknown>][] = [];
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (name, params) => {
      calls.push([name, params]);
      if (name === options.fail) throw { code: "INTERNAL", message: "disk is full" };
      if (name === "checkpoint_rewind") return options.rewind ?? { rev: 9 };
      if (name !== "checkpoint_list") return {};
      const page = { offset: 0, limit: 50, truncated: false, next_offset: null };
      return { project_id: "p", items: items.slice(0, 50), total: items.length, ...page };
    },
  };
  const held: (() => void)[] = [];
  const on = { committed: vi.fn(), notify: vi.fn() };
  const panel = (activity: readonly StudioEvent[]) => (
    <CheckpointsPanel
      client={client}
      projectId="p"
      headRev={3}
      names={NAMES}
      activity={activity}
      onCommitted={on.committed}
      onBeforeRestore={(run) => (options.ask ? held.push(run) : run())}
      onNotify={on.notify}
    />
  );
  const { rerender } = render(panel([]));
  const pinned = (record: CheckpointRecord) => {
    items.unshift(record);
    const event = { seq: 9, project_id: "p", kind: "checkpoint.pinned", timestamp_ms: 1 };
    rerender(panel([{ ...event, payload: record }]));
  };
  const sent = (name: string) => calls.filter(([n]) => n === name).map(([, params]) => params);
  return { held, on, pinned, sent };
}
const restore = () => screen.findByRole("button", { name: "Restore Before the boss" });
const save = () => fireEvent.click(screen.getByRole("button", { name: "Save checkpoint" }));

describe("CheckpointsPanel", () => {
  it("saves this version under the typed name, and lists it once the runtime says so", async () => {
    const { sent, pinned } = setup();
    const name = screen.getByRole<HTMLInputElement>("textbox", { name: "Name v3" });
    fireEvent.change(name, { target: { value: " Fair fight " } });
    save();
    await waitFor(() => expect(name.value).toBe(""));
    expect(sent("checkpoint_pin")).toEqual([{ project_id: "p", rev: 3, label: "Fair fight" }]);

    pinned(saved("chk-2", 3, "Fair fight"));
    expect(await screen.findByRole("button", { name: "Restore Fair fight" })).toBeTruthy();
  });

  it("keeps the person's own name first, then what the version is called", async () => {
    setup();
    const row = (await restore()).closest("li");
    expect(row?.querySelector("span")?.textContent).toBe(
      "Before the boss The agent says: The tide comes in sooner v1",
    );
  });

  it("restores only after unsaved edits were asked about", async () => {
    const { held, on, sent } = setup({ ask: true });
    fireEvent.click(await restore());
    expect(sent("checkpoint_rewind")).toEqual([]);
    await act(async () => held[0]?.());
    await waitFor(() => expect(on.committed).toHaveBeenCalledWith(9));
    expect(sent("checkpoint_rewind")).toEqual([{ project_id: "p", checkpoint_id: "chk-1" }]);
  });

  it.each([{}, { rev: "9" }])("falls back to the next revision for %j", async (rewind) => {
    const { on } = setup({ rewind });
    fireEvent.click(await restore());
    await waitFor(() => expect(on.committed).toHaveBeenCalledWith(4));
  });

  it("keeps the typed name when saving fails", async () => {
    const { on } = setup({ fail: "checkpoint_pin" });
    const name = screen.getByRole<HTMLInputElement>("textbox", { name: "Name v3" });
    fireEvent.change(name, { target: { value: "Fair fight" } });
    save();
    expect(await screen.findByText("disk is full")).toBeTruthy();
    expect(name.value).toBe("Fair fight");
    expect(on.notify).not.toHaveBeenCalled();
  });

  it("says a restore failed, and lets it be tried again", async () => {
    const { on } = setup({ fail: "checkpoint_rewind" });
    fireEvent.click(await restore());
    expect(await screen.findByText("disk is full")).toBeTruthy();
    expect(on.committed).not.toHaveBeenCalled();
    expect(((await restore()) as HTMLButtonElement).disabled).toBe(false);
  });

  it("says the list can't be read instead of claiming there are none", async () => {
    setup({ fail: "checkpoint_list" });
    expect(await screen.findByText("disk is full")).toBeTruthy();
    expect(screen.queryByText(/No checkpoints yet/)).toBeNull();
  });

  it.each([
    ["makes room for a new checkpoint, and moves nothing while the list loads", 0],
    ["makes room when a full page drops its oldest", 49],
  ])("%s", async (_, older) => {
    const motion = stubMotion();
    stubPlaces(placeInList);
    const { pinned } = setup({ older });
    const old = (await restore()).closest("li");
    act(motion.layout);
    expect(motion.running()).toEqual([]);

    pinned(saved("chk-2", 3, "After the boss"));
    const added = (await screen.findByText("After the boss")).closest("li");
    act(motion.layout);
    expect(motion.running(old)[0]?.frames[0]?.translate).toBe("0px -30px");
    expect(motion.running(added)).toHaveLength(1);
    motion.restore();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
});
