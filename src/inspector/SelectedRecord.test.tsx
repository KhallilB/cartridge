// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema } from "../ipc/types";
import type { ConnectionState } from "../state/studioStore";
import { SelectedRecord } from "./SelectedRecord";

const SCHEMA: EntitySchema = {
  id: "enemies",
  label: "Enemies",
  fields: [
    {
      name: "kind",
      label: "Kind",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 255, readonly: false },
      display: {
        short_label: null,
        group: null,
        member: null,
        names: "kinds",
        picture: null,
        technical: false,
      },
    },
  ],
};

type Ready = Extract<ConnectionState, { status: "ready" }>;
const readyAt = (id: string, head_rev: number): Ready => ({
  status: "ready",
  project: {
    project: { id, title: "Demo", base_blob_sha256: "0", head_rev, created_at: 0 },
    header: {
      platform_id: "gba",
      title: "DEMO",
      game_code: "DEMO",
      maker_code: "00",
      version: 0,
      header_checksum_valid: true,
      rom_size: 256,
      sha256: "0",
    },
    head_blob_sha256: "0",
    capabilities: [{ kind: "entity_edit", available: true, reason: null }],
  },
  profileId: "demo",
  schemas: [SCHEMA],
  proposals: [],
  resyncing: false,
});

/** Records answer at once; each name list waits for `answer` or `refuse`. */
function open(project: string, rev: number, own?: Readonly<Record<string, string>>) {
  const waiting = new Map<
    string,
    { resolve: (v: unknown) => void; reject: (e: unknown) => void }
  >();
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (command, { project_id, rev, list }) => {
      if (command === "change_preview") throw { code: "UNKNOWN_COMMAND", message: "no previews" };
      if (command === "entity_get") {
        const fields = { kind: { kind: "u8", value: 1 } };
        const record = { schema_id: "enemies", id: "0", fields };
        return { project_id, rev, record, names: own };
      }
      if (command === "entity_search") throw { code: "UNKNOWN_COMMAND", message: "no list" };
      const names = await new Promise((resolve, reject) =>
        waiting.set(`${project_id}@${rev}`, { resolve, reject }),
      );
      return { project_id, rev, list, names };
    },
  };
  const at = (id: string, headRev: number) => (
    <SelectedRecord
      ready={readyAt(id, headRev)}
      schema={SCHEMA}
      entityId="0"
      client={client}
      onReload={async () => {}}
      onBeforeCommit={(run) => run()}
      onNotify={() => {}}
      onUnsavedChange={() => {}}
      agentFocus={null}
      followAgent={false}
      title="Moss Guard"
    />
  );
  const { rerender } = render(at(project, rev));
  const settle = () => act(() => vi.advanceTimersByTimeAsync(0));
  return {
    settle,
    show: async (id: string, headRev: number) => {
      rerender(at(id, headRev));
      await settle();
    },
    answer: async (key: string, name: string) => {
      waiting.get(key)?.resolve([{ value: 1, name }]);
      await settle();
    },
    refuse: async (key: string) => {
      waiting.get(key)?.reject({ code: "INVALID_PARAMS", message: "damaged table" });
      await settle();
    },
  };
}

const named = () => screen.queryByRole("combobox", { name: "Kind" });
const numbered = () => screen.queryByRole<HTMLInputElement>("textbox", { name: "Kind" });
const version = () => screen.getByRole("form").querySelector("header")?.textContent;

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("SelectedRecord names", () => {
  it("opens the record once its names are in, so no control is swapped under the user", async () => {
    const record = open("p1", 2);
    await record.settle();
    expect(numbered()).toBeNull();
    expect(screen.getByText("Loading…")).toBeTruthy();

    await record.answer("p1@2", "Beast");
    expect(named()?.textContent).toBe("Beast");
  });

  it("uses the record's own name for what it holds", async () => {
    const record = open("p1", 2, { kind: "Old friend" });
    await record.settle();
    await record.answer("p1@2", "Beast");
    expect(named()?.textContent).toBe("Old friend");
  });

  it("keeps the old record, locked, until the new version's names arrive", async () => {
    const record = open("p1", 2);
    await record.settle();
    await record.answer("p1@2", "Beast");

    await record.show("p1", 3);
    expect(named()?.textContent).toBe("Beast");
    expect(named()?.getAttribute("aria-readonly")).toBe("true");
    expect(version()).toContain("v2");
    expect(screen.getByText("Updating…")).toBeTruthy();

    // A newer version overtakes the one still loading, whose late names are then ignored.
    await record.show("p1", 4);
    await record.answer("p1@3", "Late beast");
    expect(named()?.textContent).toBe("Beast");
    expect(version()).toContain("v2");
    await record.answer("p1@4", "New beast");
    expect(named()?.textContent).toBe("New beast");
    expect(version()).toContain("v4");
    expect(screen.getByText("No changes")).toBeTruthy();
  });

  it("shows plain numbers when the new version's names can't be read", async () => {
    const record = open("p1", 2);
    await record.settle();
    await record.answer("p1@2", "Beast");
    await record.show("p1", 3);
    await record.refuse("p1@3");
    expect(named()).toBeNull();
    expect(numbered()?.value).toBe("1");
    expect(version()).toContain("v3");
  });

  it("never shows one project's names in another", async () => {
    const record = open("p1", 2);
    await record.settle();
    await record.answer("p1@2", "Beast");
    await record.show("p2", 2);
    expect(named()).toBeNull();
    expect(screen.getByText("Loading…")).toBeTruthy();
    await record.answer("p2@2", "Golem");
    expect(named()?.textContent).toBe("Golem");
  });

  it("stops waiting for names that never come, and keeps the number once it is shown", async () => {
    const record = open("p1", 2);
    await act(() => vi.advanceTimersByTimeAsync(10_000));
    const input = numbered();
    expect(input?.readOnly).toBe(false);

    input?.focus();
    fireEvent.change(input as HTMLInputElement, { target: { value: "2" } });
    await record.answer("p1@2", "Beast");
    expect(document.activeElement).toBe(numbered());
    expect(numbered()?.value).toBe("2");
  });

  it("forwards availability from entity_get so CanBeStored and NotStored fields render", async () => {
    const schemaWithUnavailable: EntitySchema = {
      ...SCHEMA,
      fields: [
        ...SCHEMA.fields,
        {
          name: "gear",
          label: "Gear",
          field_type: { kind: "u16" },
          constraints: { min: 0, max: 200, readonly: false },
          display: {
            short_label: "Gear",
            group: "Loadout",
            member: null,
            names: null,
            picture: null,
            technical: false,
          },
        },
        {
          name: "trait",
          label: "Trait",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 255, readonly: true },
          display: {
            short_label: "Trait",
            group: "Loadout",
            member: null,
            names: null,
            picture: null,
            technical: false,
          },
        },
      ],
    };
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, { project_id, rev, list }) => {
        if (command === "change_preview") throw { code: "UNKNOWN_COMMAND", message: "no previews" };
        if (command === "entity_search") throw { code: "UNKNOWN_COMMAND", message: "no list" };
        if (command === "entity_get") {
          return {
            project_id,
            rev,
            record: { schema_id: "enemies", id: "0", fields: { kind: { kind: "u8", value: 1 } } },
            names: {},
            limits: {},
            availability: {
              gear: { state: "can_be_stored", reason: "Layout lacks gear slot." },
              trait: { state: "not_stored", reason: "Always worked out." },
            },
          };
        }
        return { project_id, rev, list, names: [{ value: 1, name: "Beast" }] };
      },
    };
    render(
      <SelectedRecord
        ready={{ ...readyAt("p-avail", 2), schemas: [schemaWithUnavailable] }}
        schema={schemaWithUnavailable}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Moss Guard"
      />,
    );
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByText("Layout lacks gear slot.")).toBeTruthy();
    expect(screen.getByText("Always worked out.")).toBeTruthy();
  });

  it("flows EnableStorageAction and member add/reorder through preview and save in Records", async () => {
    const orderList = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => ({ kind: "u8" as const, value })),
    });
    const crewSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
        new_slot_sentinel: 255,
        groups: ["Basics", "Loadout"],
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "has_gear",
          label: "Has gear",
          field_type: { kind: "bool" },
          constraints: { min: null, max: null, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: null,
            names: null,
            picture: null,
            technical: true,
          },
        },
        {
          name: "crew_size",
          label: "Crew size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: null,
            names: null,
            picture: null,
            technical: true,
          },
        },
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: null,
            names: null,
            picture: null,
            technical: true,
          },
        },
        ...[0, 1, 2].flatMap((slot) => [
          {
            name: `crew_${slot}_lvl`,
            label: `Member ${slot + 1} level`,
            field_type: { kind: "u8" as const },
            constraints: { min: 1, max: 100, readonly: false },
            display: {
              short_label: "Level",
              group: "Crew",
              member: slot,
              member_group: "Basics",
              names: null,
              picture: null,
              technical: false,
            },
          },
          {
            name: `crew_${slot}_gear`,
            label: `Member ${slot + 1} gear`,
            field_type: { kind: "u8" as const },
            constraints: { min: 0, max: 50, readonly: false },
            display: {
              short_label: "Gear",
              group: "Crew",
              member: slot,
              member_group: "Loadout",
              names: null,
              picture: null,
              technical: false,
            },
          },
        ]),
      ],
    };

    const baseFields = {
      has_gear: { kind: "bool" as const, value: false },
      crew_size: { kind: "u8" as const, value: 2 },
      crew_order: orderList(0, 1),
      crew_0_lvl: { kind: "u8" as const, value: 12 },
      crew_1_lvl: { kind: "u8" as const, value: 18 },
    };
    const baseAvailability = {
      crew_0_gear: {
        state: "can_be_stored" as const,
        reason: "Layout lacks gear slot.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds a gear slot to every member.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
      crew_1_gear: {
        state: "can_be_stored" as const,
        reason: "Layout lacks gear slot.",
        enable_action: {
          label: "Enable gear",
          impact: "Adds a gear slot to every member.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    const proposed: Record<string, unknown>[] = [];
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        if (command === "entity_search") throw { code: "UNKNOWN_COMMAND", message: "no list" };
        if (command === "entity_get") {
          return {
            project_id: params.project_id,
            rev: params.rev,
            record: { schema_id: "squads", id: "0", fields: baseFields },
            names: {},
            limits: { crew_size: { min: 1, max: 4, reason: null } },
            availability: baseAvailability,
          };
        }
        if (command === "change_preview") {
          const edits = (params.edits as { fields: Record<string, unknown> }[])[0]?.fields ?? {};
          const upgraded = (edits.has_gear as { value?: boolean } | undefined)?.value === true;
          const nextOrder = edits.crew_order as { value?: { value: number }[] } | undefined;
          const afterFields: Record<string, unknown> = {
            ...baseFields,
            ...edits,
            ...(upgraded
              ? {
                  crew_0_gear: { kind: "u8", value: 0 },
                  crew_1_gear: { kind: "u8", value: 0 },
                }
              : {}),
            ...(nextOrder?.value && nextOrder.value.length === 3
              ? {
                  crew_2_lvl: { kind: "u8", value: 5 },
                  ...(upgraded ? { crew_2_gear: { kind: "u8", value: 0 } } : {}),
                }
              : {}),
          };
          return {
            project_id: params.project_id,
            rev: params.rev,
            records: [
              {
                schema_id: "squads",
                entity_id: "0",
                before: {
                  record: { schema_id: "squads", id: "0", fields: baseFields },
                  names: {},
                  limits: { crew_size: { min: 1, max: 4, reason: null } },
                  availability: baseAvailability,
                  outcome: null,
                },
                after: {
                  record: { schema_id: "squads", id: "0", fields: afterFields },
                  names: {},
                  limits: { crew_size: { min: 1, max: 4, reason: null } },
                  ...(upgraded ? {} : { availability: baseAvailability }),
                  outcome: null,
                },
                notes: [],
                error: null,
              },
            ],
          };
        }
        if (command === "entity_propose") {
          proposed.push(params.fields as Record<string, unknown>);
          return { id: "prop-1" };
        }
        if (command === "changes_commit") {
          return { rev: 3 };
        }
        return {};
      },
    };

    render(
      <SelectedRecord
        ready={{ ...readyAt("p-crew", 2), schemas: [crewSchema] }}
        schema={crewSchema}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Deck Crew"
      />,
    );
    await act(() => vi.advanceTimersByTimeAsync(0));

    // Click Enable gear -> change_preview returns after without can_be_stored -> Gear input appears.
    fireEvent.click(screen.getByRole("button", { name: "Enable gear" }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    const gearInput = screen.getByRole<HTMLInputElement>("textbox", { name: "Gear" });
    expect(gearInput.value).toBe("0");

    // Edit newly enabled Gear, then click Undo for Enable gear -> reverts both with 0 changes left.
    fireEvent.change(gearInput, { target: { value: "7" } });
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Undo enabling gear/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(screen.getByRole("button", { name: "Enable gear" })).toBeTruthy();
    expect(screen.getByText("No changes")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();

    // Re-enable gear, add member 3, expand member 3, and edit its Level before saving atomically.
    fireEvent.click(screen.getByRole("button", { name: "Enable gear" }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Add member/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /3\. New member/i }));
    const newLevel = screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
    expect(newLevel.value).toBe("5");
    fireEvent.change(newLevel, { target: { value: "25" } });
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(() => vi.advanceTimersByTimeAsync(200));

    expect(proposed).toEqual([
      {
        has_gear: { kind: "bool", value: true },
        crew_order: orderList(0, 1, 255),
        crew_2_lvl: { kind: "u8", value: 25 },
      },
    ]);
  });

  it("clears moved/removed member edits and raw errors across reorder, add-edit-move, and remove-readd", async () => {
    const orderList = (...nums: number[]) => ({
      kind: "list" as const,
      value: nums.map((value) => ({ kind: "u8" as const, value })),
    });
    const crewSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 4,
        count_field: "crew_size",
        order_field: "crew_order",
        new_slot_sentinel: 255,
        groups: ["Basics"],
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_size",
          label: "Crew size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 4, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: null,
            names: null,
            picture: null,
            technical: true,
          },
        },
        {
          name: "crew_order",
          label: "Crew order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 4,
          },
          constraints: { min: null, max: null, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: null,
            names: null,
            picture: null,
            technical: true,
          },
        },
        ...[0, 1, 2].map((slot) => ({
          name: `crew_${slot}_lvl`,
          label: `Member ${slot + 1} level`,
          field_type: { kind: "u8" as const },
          constraints: { min: 1, max: 100, readonly: false },
          display: {
            short_label: "Level",
            group: "Crew",
            member: slot,
            member_group: "Basics",
            names: null,
            picture: null,
            technical: false,
          },
        })),
      ],
    };
    const baseFields = {
      crew_size: { kind: "u8" as const, value: 2 },
      crew_order: orderList(0, 1),
      crew_0_lvl: { kind: "u8" as const, value: 12 },
      crew_1_lvl: { kind: "u8" as const, value: 18 },
    };
    const proposed: Record<string, unknown>[] = [];
    const client: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        if (command === "entity_search") throw { code: "UNKNOWN_COMMAND", message: "no list" };
        if (command === "entity_get") {
          return {
            project_id: params.project_id,
            rev: params.rev,
            record: { schema_id: "squads", id: "0", fields: baseFields },
            names: {},
            limits: { crew_size: { min: 1, max: 4, reason: null } },
          };
        }
        if (command === "change_preview") {
          const edits = (params.edits as { fields: Record<string, unknown> }[])[0]?.fields ?? {};
          const nextOrder = edits.crew_order as { value?: { value: number }[] } | undefined;
          const afterFields: Record<string, unknown> = {
            ...baseFields,
            ...edits,
            ...(nextOrder?.value && nextOrder.value.length === 3
              ? { crew_2_lvl: { kind: "u8", value: 5 } }
              : {}),
          };
          return {
            project_id: params.project_id,
            rev: params.rev,
            records: [
              {
                schema_id: "squads",
                entity_id: "0",
                before: {
                  record: { schema_id: "squads", id: "0", fields: baseFields },
                  names: {},
                  limits: { crew_size: { min: 1, max: 4, reason: null } },
                  outcome: null,
                },
                after: {
                  record: { schema_id: "squads", id: "0", fields: afterFields },
                  names: {},
                  limits: { crew_size: { min: 1, max: 4, reason: null } },
                  outcome: null,
                },
                notes: [
                  {
                    field: "crew_size",
                    text: "Shared crew pointer will move on save.",
                    offer: null,
                  },
                ],
                error: null,
              },
            ],
          };
        }
        if (command === "entity_propose") {
          proposed.push(params.fields as Record<string, unknown>);
          return { id: `prop-${proposed.length}` };
        }
        if (command === "changes_commit") return { rev: 3 };
        return {};
      },
    };

    render(
      <SelectedRecord
        ready={{ ...readyAt("p-crew", 2), schemas: [crewSchema] }}
        schema={crewSchema}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Deck Crew"
      />,
    );
    await act(() => vi.advanceTimersByTimeAsync(0));

    // (a) Edit slot 0 -> reorder [1, 0] -> crew_0_lvl edit is cleared (not written to member 2!).
    const slot0Lvl = screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
    fireEvent.change(slot0Lvl, { target: { value: "99" } });
    await act(() => vi.advanceTimersByTimeAsync(200));
    // Shared-pointer note on technical crew_size surfaces outside collapsed Technical details.
    expect(screen.getByText("Shared crew pointer will move on save.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Move .*position 2\) up/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(proposed[0]).toEqual({ crew_order: orderList(1, 0) });

    // Discard & test (c) add -> edit new slot -> move new slot.
    fireEvent.click(screen.getByRole("button", { name: /Undo .*order/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Add member/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /3\. New member/i }));
    const newLvl = screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
    fireEvent.change(newLvl, { target: { value: "77" } });
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Move .*position 3\) up/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(proposed[1]).toEqual({ crew_order: orderList(0, 255, 1) });

    // (d) Undo order -> edit slot 1 -> remove slot 1 -> re-add -> stale slot 1 edit never resurrects.
    fireEvent.click(screen.getByRole("button", { name: /Undo .*order/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /^Member 2$/ }));
    const slot1Lvl = screen.getByRole<HTMLInputElement>("textbox", { name: "Level" });
    fireEvent.change(slot1Lvl, { target: { value: "88" } });
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Remove .*position 2/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: /Add member/i }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(() => vi.advanceTimersByTimeAsync(200));
    expect(proposed[2]).toEqual({ crew_order: orderList(0, 255) });
  });
});
