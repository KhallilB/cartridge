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
});
