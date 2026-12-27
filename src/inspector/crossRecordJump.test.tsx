// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDisplay } from "../ipc/types";
import type { ConnectionState } from "../state/studioStore";
import { SelectedRecord } from "./SelectedRecord";

const BASE_DISPLAY: FieldDisplay = {
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
};

const SQUADS_SCHEMA: EntitySchema = {
  id: "squads",
  label: "Squads",
  fields: [
    {
      name: "title",
      label: "Title",
      field_type: { kind: "text", max_len: 16 },
      constraints: { min: null, max: null, readonly: false },
      display: { ...BASE_DISPLAY, group: "Leader" },
    },
    {
      name: "role",
      label: "Role",
      field_type: { kind: "u16" },
      constraints: { min: 1, max: 50, readonly: false },
      display: { ...BASE_DISPLAY, group: "Leader", names: "roles", link_schema: "roles" },
    },
    {
      name: "skills",
      label: "Skills",
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 50, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
      },
      constraints: { min: null, max: null, readonly: false },
      display: { ...BASE_DISPLAY, group: "Loadout", names: "skills", link_schema: "skills" },
    },
  ],
};

const ROLES_SCHEMA: EntitySchema = {
  id: "roles",
  label: "Roles",
  fields: [
    {
      name: "name",
      label: "Role name",
      field_type: { kind: "text", max_len: 16 },
      constraints: { min: null, max: null, readonly: false },
      display: BASE_DISPLAY,
    },
    {
      name: "power",
      label: "Power",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 255, readonly: false },
      display: BASE_DISPLAY,
    },
  ],
};

const SKILLS_SCHEMA: EntitySchema = {
  id: "skills",
  label: "Skills",
  fields: [
    {
      name: "name",
      label: "Skill name",
      field_type: { kind: "text", max_len: 16 },
      constraints: { min: null, max: null, readonly: false },
      display: BASE_DISPLAY,
    },
    {
      name: "cost",
      label: "Cost",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 99, readonly: false },
      display: BASE_DISPLAY,
    },
  ],
};

type Ready = Extract<ConnectionState, { status: "ready" }>;

const readyAt = (head_rev = 1): Ready => ({
  status: "ready",
  project: {
    project: { id: "p-jump", title: "Demo", base_blob_sha256: "0", head_rev, created_at: 0 },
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
  schemas: [SQUADS_SCHEMA, ROLES_SCHEMA, SKILLS_SCHEMA],
  proposals: [],
  resyncing: false,
});

function makeClient(): StudioClient {
  return {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (command, params) => {
      const { project_id, rev, schema_id, entity_id, list } = params as Record<string, unknown>;
      if (command === "change_preview" || command === "entity_search") {
        throw { code: "UNKNOWN_COMMAND", message: "unused" };
      }
      if (command === "entity_names") {
        const names =
          list === "roles"
            ? [
                { value: 1, name: "Helmsman", detail: "Bridge" },
                { value: 2, name: "Navigator", detail: "Charts" },
              ]
            : [
                { value: 1, name: "Slash", detail: "Blade · 70" },
                { value: 2, name: "Bolt", detail: "Spark · 90" },
              ];
        return { project_id, rev, list, names };
      }
      if (command === "entity_get") {
        if (schema_id === "squads") {
          return {
            project_id,
            rev,
            record: {
              schema_id: "squads",
              id: String(entity_id),
              fields: {
                title: { kind: "text", value: "Harbor Crew" },
                role: { kind: "u16", value: 1 },
                skills: { kind: "list", value: [{ kind: "u16", value: 2 }] },
              },
            },
            names: { role: "Helmsman", skills: "Bolt" },
            limits: {},
            derived: [
              {
                id: "rank",
                label: "Fleet rank",
                value: "Vanguard",
                reason: "Worked out from assigned role.",
                decided_by: [
                  {
                    kind: "record",
                    record: { schema_id: "roles", id: "2" },
                    label: "Navigator",
                  },
                ],
                items: [
                  {
                    text: "Slash",
                    detail: "Default",
                    target: { schema_id: "skills", id: "1" },
                  },
                ],
              },
            ],
          };
        }
        if (schema_id === "roles") {
          const isNav = entity_id === "2";
          return {
            project_id,
            rev,
            record: {
              schema_id: "roles",
              id: String(entity_id),
              fields: {
                name: { kind: "text", value: isNav ? "Navigator" : "Helmsman" },
                power: { kind: "u8", value: isNav ? 65 : 80 },
              },
            },
            names: {},
            limits: {},
          };
        }
        if (schema_id === "skills") {
          const isBolt = entity_id === "2";
          return {
            project_id,
            rev,
            record: {
              schema_id: "skills",
              id: String(entity_id),
              fields: {
                name: { kind: "text", value: isBolt ? "Bolt" : "Slash" },
                cost: { kind: "u8", value: isBolt ? 15 : 10 },
              },
            },
            names: {},
            limits: {},
          };
        }
      }
      throw { code: "UNKNOWN_COMMAND", message: `unexpected ${command}` };
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

describe("Cross-record jump with return stack", () => {
  it("opens a linked record from link_schema, OrderedListField item, or ValueOrigin::Record and returns without losing unsaved edits", async () => {
    const onBeforeCommit = vi.fn((run: () => void) => run());
    const onUnsavedChange = vi.fn();

    render(
      <div style={{ width: "390px" }}>
        <SelectedRecord
          ready={readyAt(1)}
          schema={SQUADS_SCHEMA}
          entityId="0"
          client={makeClient()}
          onReload={async () => {}}
          onBeforeCommit={onBeforeCommit}
          onNotify={() => {}}
          onUnsavedChange={onUnsavedChange}
          agentFocus={null}
          followAgent={false}
          title="Harbor Crew"
        />
      </div>,
    );
    await settle();

    // Edit the Squad's title without saving.
    const titleInput = screen.getByRole<HTMLInputElement>("textbox", { name: "Title" });
    fireEvent.change(titleInput, { target: { value: "Storm Crew" } });
    expect(titleInput.value).toBe("Storm Crew");
    expect(screen.getByText("1 change, not saved")).toBeTruthy();

    // 1. Jump via FieldDisplay.link_schema on Role field -> opens Roles 1 (Helmsman) without discarding edits.
    const roleJump = screen.getByRole("button", { name: "Open Helmsman" });
    expect(roleJump.hasAttribute("title")).toBe(false);
    fireEvent.click(roleJump);
    await settle();

    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Role name" }).value).toBe(
      "Helmsman",
    );
    // Back button names the prior record and never prompted a discard dialog.
    const backBtn = screen.getByRole("button", { name: /Back to Harbor Crew/ });
    expect(backBtn.hasAttribute("title")).toBe(false);
    fireEvent.click(backBtn);
    await settle();

    // Unsaved edit ("Storm Crew") is restored intact!
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Storm Crew",
    );
    expect(screen.getByText("1 change, not saved")).toBeTruthy();

    // 2. Jump via OrderedListField item link_schema -> opens Skills 2 (Bolt) and returns with edits intact.
    const listItems = screen.getAllByRole("listitem");
    const skillJump = within(listItems[0] as HTMLElement).getByRole("button", {
      name: "Open Bolt",
    });
    fireEvent.click(skillJump);
    await settle();

    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Skill name" }).value).toBe(
      "Bolt",
    );
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Storm Crew",
    );

    // 3. Jump via ValueOrigin::Record in DerivedSection -> opens Roles 2 (Navigator) and returns.
    const originJump = screen.getByRole("button", { name: /Navigator/ });
    fireEvent.click(originJump);
    await settle();

    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Role name" }).value).toBe(
      "Navigator",
    );
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Storm Crew",
    );

    // 4. Jump via DerivedListItem.target -> opens Skills 1 (Slash) and returns.
    const derivedItemJump = screen.getByRole("button", { name: /Slash/ });
    fireEvent.click(derivedItemJump);
    await settle();

    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Skill name" }).value).toBe(
      "Slash",
    );
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Storm Crew",
    );

    // Stashed dirty drafts were reported while jumped so leaving the project still guards them.
    expect(onUnsavedChange).toHaveBeenCalledWith("stashed", true);
    expect(onBeforeCommit).not.toHaveBeenCalled();
  });

  it("preserves unsaved edits across a revision bump while jumped, and resets cleanly on later revisions", async () => {
    const client = makeClient();
    const { rerender } = render(
      <SelectedRecord
        ready={readyAt(1)}
        schema={SQUADS_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Harbor Crew"
      />,
    );
    await settle();

    fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
      target: { value: "Rebased Crew" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open Helmsman" }));
    await settle();

    // Revision advances to v2 while inspecting the linked record.
    rerender(
      <SelectedRecord
        ready={readyAt(2)}
        schema={SQUADS_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Harbor Crew"
      />,
    );
    await settle();

    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    await settle();

    // Unsaved edit is rebased onto v2 cleanly.
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Rebased Crew",
    );

    // Once a subsequent revision (v3) lands on this record without a new Back restore, draft resets cleanly.
    rerender(
      <SelectedRecord
        ready={readyAt(3)}
        schema={SQUADS_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Harbor Crew"
      />,
    );
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Harbor Crew",
    );
  });
});
