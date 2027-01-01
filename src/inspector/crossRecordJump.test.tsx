// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDisplay } from "../ipc/types";
import type { ConnectionState } from "../state/studioStore";
import { DiscardEditsDialog } from "./DiscardEditsDialog";
import { SelectedRecord } from "./SelectedRecord";
import { createDraft, updateDraftField } from "./model";
import { rebaseRestoredDraft } from "./returnStack";
import { useUnsavedEdits } from "./useUnsavedEdits";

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
    {
      name: "signature",
      label: "Signature skill",
      field_type: { kind: "u16" },
      constraints: { min: 1, max: 50, readonly: false },
      display: { ...BASE_DISPLAY, names: "skills", link_schema: "skills" },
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

/** Saved in version 1. */
const SAVED: Ready["proposals"][number] = {
  id: "p",
  project_id: "p-jump",
  request_id: "r",
  expected_revision: 1,
  patch_json: JSON.stringify({ kind: "checkpoint_rewind", checkpoint_id: "k" }),
  status: "committed",
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
};
/** Each version only changes values, unless a test says otherwise. */
const edited = (expected_revision: number) => ({
  ...SAVED,
  id: `e${expected_revision}`,
  request_id: `e${expected_revision}`,
  expected_revision,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    patches: [{ offset: 0, bytes: [1] }],
    schema_id: "roles",
    entity_id: "1",
    fields: { name: { kind: "text", value: "Mate" } },
  }),
});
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
  proposals: Array.from({ length: head_rev }, (_, at) => edited(at)),
  resyncing: false,
});

function makeClient(opts?: {
  readonly failTarget?: { readonly schema_id: string; readonly entity_id: string };
}): StudioClient {
  return {
    mode: "tauri",
    listCommands: async () => [],
    subscribeStudioEvents: () => () => {},
    invokeCommand: async (command, params) => {
      const { project_id, rev, schema_id, entity_id, list } = params as Record<string, unknown>;
      if (command === "change_preview" || command === "entity_search") {
        throw { code: "UNKNOWN_COMMAND", message: "unused" };
      }
      if (command === "entity_propose") {
        return { id: "prop-1" };
      }
      if (command === "changes_commit") {
        return { rev: Number(rev ?? 1) + 1 };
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
        if (
          opts?.failTarget &&
          opts.failTarget.schema_id === schema_id &&
          opts.failTarget.entity_id === String(entity_id)
        ) {
          throw { code: "NOT_FOUND", message: "Target record unavailable" };
        }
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
                signature: { kind: "u16", value: isNav ? 2 : 1 },
              },
            },
            names: { signature: isNav ? "Bolt" : "Slash" },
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

  it("opens the record that took over the id of a deleted one", async () => {
    const onGone = vi.fn();
    render(
      <SelectedRecord
        ready={{ ...readyAt(2), proposals: [SAVED] }}
        schema={SQUADS_SCHEMA}
        entityId="0"
        client={makeClient()}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        changes={new Map([[SAVED.request_id, { op: "delete", schema_id: "squads", id: "0" }]])}
        onGone={onGone}
        agentFocus={null}
        followAgent={false}
        title="Harbor Crew"
      />,
    );
    await settle();
    expect(screen.getByRole("textbox", { name: "Title" })).toBeTruthy();
    expect(onGone).not.toHaveBeenCalled();
  });

  it.each([
    ["while the record is on its way back", false],
    ["while leaving the other one is asked about", true],
  ])("drops a set aside draft when records move %s", async (_, asks) => {
    const client = makeClient();
    const onNotify = vi.fn();
    const at = (rev: number, proposals = readyAt(rev).proposals) => (
      <SelectedRecord
        ready={{ ...readyAt(rev), proposals }}
        schema={SQUADS_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={onNotify}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Harbor Crew"
      />
    );
    const { rerender } = render(at(1));
    await settle();
    fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
      target: { value: "Storm Crew" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open Helmsman" }));
    await settle();
    if (asks)
      fireEvent.change(screen.getByRole("textbox", { name: "Role name" }), {
        target: { value: "First Mate" },
      });
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    // The record's own Discard comes after the question.
    const discard = asks ? screen.getAllByRole("button", { name: "Discard" })[0] : undefined;
    rerender(at(2, [SAVED]));
    if (discard) fireEvent.click(discard);
    await settle();
    expect(screen.queryByDisplayValue("Storm Crew")).toBeNull();
    expect(onNotify.mock.calls.map(([notice]) => notice.title)).toEqual([
      "Unsaved changes to Harbor Crew were dropped",
    ]);
  });

  it("supports multi-hop return stacks and guards child edits on Back without false save warnings", async () => {
    const client = makeClient();
    function Harness() {
      const [rev, setRev] = useState(1);
      const focusRef = useRef<HTMLDivElement>(null);
      const { guards, question } = useUnsavedEdits(() => []);
      return (
        <div ref={focusRef} tabIndex={-1}>
          <SelectedRecord
            ready={readyAt(rev)}
            schema={SQUADS_SCHEMA}
            entityId="0"
            client={client}
            onReload={async () => setRev((r) => r + 1)}
            onBeforeCommit={guards.record.onBeforeCommit}
            onLeaveCurrent={guards.leaveCurrentRecord}
            onNotify={() => {}}
            onUnsavedChange={guards.record.onUnsavedChange}
            agentFocus={null}
            followAgent={false}
            title="Harbor Crew"
          />
          <DiscardEditsDialog {...question} discardFocusRef={focusRef} />
        </div>
      );
    }

    render(<Harness />);
    await settle();

    // Edit A (Squads 0), jump A -> B (Roles 1), edit B, jump B -> C (Skills 1).
    fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
      target: { value: "Alpha Crew" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open Helmsman" }));
    await settle();

    fireEvent.change(screen.getByRole("textbox", { name: "Role name" }), {
      target: { value: "First Mate" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open Slash" }));
    await settle();

    // Edit C (Skills 1) and click Back: must ask before discarding C's unsaved edits!
    fireEvent.change(screen.getByRole("textbox", { name: "Skill name" }), {
      target: { value: "Rending Slash" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Back to Helmsman/ }));
    expect(screen.getByRole("dialog", { name: "Discard unsaved edits?" })).toBeTruthy();

    // Keep editing preserves C and keeps the return stack untouched.
    fireEvent.click(screen.getByRole("button", { name: "Keep editing" }));
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Skill name" }).value).toBe(
      "Rending Slash",
    );

    // Saving C does NOT falsely prompt about stashed parent edits on A/B!
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(() => vi.advanceTimersByTimeAsync(250));
    expect(screen.queryByRole("dialog")).toBeNull();

    // Now C is clean: Back returns directly to B with B's unsaved edit ("First Mate") intact.
    fireEvent.click(screen.getByRole("button", { name: /Back to Helmsman/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Role name" }).value).toBe(
      "First Mate",
    );

    // B still has unsaved edits: clicking Back to A asks before discarding B's edits, and Discard restores A!
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    expect(screen.getByRole("dialog", { name: "Discard unsaved edits?" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Discard edits" }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Alpha Crew",
    );
  });

  it("keeps Back rendered when a jumped target fails to load, and clears stack on sidebar selection", async () => {
    const client = makeClient({ failTarget: { schema_id: "roles", entity_id: "1" } });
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
      target: { value: "Rescued Crew" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Open Helmsman" }));
    await settle();

    // Target failed to read, yet Back button is still present and recovers parent edits.
    expect(screen.getByText("Target record unavailable")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Back to Harbor Crew/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Rescued Crew",
    );

    // Jump again, then select another record in the sidebar: return stack clears cleanly.
    fireEvent.click(screen.getByRole("button", { name: "Open Helmsman" }));
    await settle();
    rerender(
      <SelectedRecord
        ready={readyAt(1)}
        schema={SKILLS_SCHEMA}
        entityId="1"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Slash"
      />,
    );
    await settle();
    expect(screen.queryByRole("button", { name: /Back to/ })).toBeNull();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Skill name" }).value).toBe(
      "Slash",
    );
  });

  it("uses a plain Back tooltip when parent has no unsaved edits and ignores self-jumps", async () => {
    const selfSchema: EntitySchema = {
      id: "nodes",
      label: "Nodes",
      fields: [
        {
          name: "name",
          label: "Node name",
          field_type: { kind: "text", max_len: 16 },
          constraints: { min: null, max: null, readonly: false },
          display: BASE_DISPLAY,
        },
        {
          name: "next",
          label: "Next node",
          field_type: { kind: "u16" },
          constraints: { min: 0, max: 10, readonly: false },
          display: { ...BASE_DISPLAY, link_schema: "nodes" },
        },
      ],
    };
    const selfClient: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        const { project_id, rev, entity_id } = params as Record<string, unknown>;
        if (command === "change_preview" || command === "entity_search") {
          throw { code: "UNKNOWN_COMMAND", message: "unused" };
        }
        const isFirst = String(entity_id) === "0";
        return {
          project_id,
          rev,
          record: {
            schema_id: "nodes",
            id: String(entity_id),
            fields: {
              name: { kind: "text", value: isFirst ? "Origin" : "Peer" },
              next: { kind: "u16", value: isFirst ? 1 : 1 },
            },
          },
          names: {},
          limits: {},
        };
      },
    };

    render(
      <SelectedRecord
        ready={{ ...readyAt(1), schemas: [selfSchema] }}
        schema={selfSchema}
        entityId="0"
        client={selfClient}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Origin"
      />,
    );
    await settle();

    // Jump from clean Origin (0) -> Peer (1): tooltip must not claim unsaved edits exist.
    fireEvent.click(screen.getByRole("button", { name: "Open 1" }));
    await settle();
    const backBtn = screen.getByRole("button", { name: /Back to Origin/ });
    act(() => backBtn.focus());
    await settle();
    expect(screen.getByText("Return to Origin")).toBeTruthy();
    expect(screen.queryByText(/restore unsaved edits/)).toBeNull();

    // Clicking Peer (1)'s self-link (next = 1) does not push a self-referential "Back to Peer" frame.
    fireEvent.click(screen.getByRole("button", { name: "Open 1" }));
    await settle();
    expect(screen.getByRole("button", { name: /Back to Origin/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Back to Peer/ })).toBeNull();
  });

  it("drops removed fields during rebaseRestoredDraft so shrunk records leave no ghost unsaved count", () => {
    const beforeRecord = {
      schema_id: "squads",
      id: "0",
      fields: {
        title: { kind: "text" as const, value: "Harbor Crew" },
        member_1_lvl: { kind: "u8" as const, value: 12 },
      },
    };
    let stashed = createDraft(beforeRecord);
    stashed = updateDraftField(stashed, "title", { kind: "text", value: "Storm Crew" });
    stashed = updateDraftField(stashed, "member_1_lvl", { kind: "u8", value: 25 });

    // Concurrent revision removed member_1_lvl from the record.
    const afterRecord = {
      schema_id: "squads",
      id: "0",
      fields: {
        title: { kind: "text" as const, value: "Harbor Crew" },
      },
    };
    const rebased = rebaseRestoredDraft(afterRecord, {
      token: 1,
      schema_id: "squads",
      entity_id: "0",
      rev: 1,
      draft: stashed,
    });
    expect(rebased.values.title).toEqual({ kind: "text", value: "Storm Crew" });
    expect(Object.hasOwn(rebased.values, "member_1_lvl")).toBe(false);
    expect([...rebased.dirtyFields]).toEqual(["title"]);
  });

  it("guards jumping away when a pointer input holds half-typed invalid text", async () => {
    const ptrSchema: EntitySchema = {
      id: "nodes",
      label: "Nodes",
      fields: [
        {
          name: "next",
          label: "Next",
          field_type: { kind: "u16" },
          constraints: { min: 0, max: 10, readonly: false },
          display: { ...BASE_DISPLAY, link_schema: "nodes" },
        },
        {
          name: "addr",
          label: "Address",
          field_type: { kind: "pointer" },
          constraints: { min: null, max: null, readonly: false },
          display: BASE_DISPLAY,
        },
      ],
    };
    const ptrClient: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        const { project_id, rev, entity_id } = params as Record<string, unknown>;
        if (command === "change_preview" || command === "entity_search") {
          throw { code: "UNKNOWN_COMMAND", message: "unused" };
        }
        return {
          project_id,
          rev,
          record: {
            schema_id: "nodes",
            id: String(entity_id),
            fields: {
              next: { kind: "u16", value: 1 },
              addr: { kind: "pointer", value: 0x08000100 },
            },
          },
          names: {},
          limits: {},
        };
      },
    };
    const onLeaveCurrent = vi.fn((run: () => void) => run());

    render(
      <SelectedRecord
        ready={{ ...readyAt(1), schemas: [ptrSchema] }}
        schema={ptrSchema}
        entityId="0"
        client={ptrClient}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onLeaveCurrent={onLeaveCurrent}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Node 0"
      />,
    );
    await settle();

    // Type invalid hex into the pointer box, then click the link to jump.
    const addrInput = screen.getByLabelText("Address");
    fireEvent.change(addrInput, { target: { value: "0xZZZ" } });
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Open 1" }));
    await settle();

    expect(onLeaveCurrent).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: /Back to Node 0/ })).toBeTruthy();
  });

  it("preserves edits to preview-created fields whose enable_action is also restored", () => {
    const record = {
      schema_id: "squads",
      id: "0",
      fields: {
        has_gear: { kind: "bool" as const, value: false },
      },
    };
    let stashed = createDraft(record);
    stashed = updateDraftField(stashed, "has_gear", { kind: "bool", value: true });
    stashed = updateDraftField(stashed, "gear", { kind: "u16", value: 42 });

    const availability = {
      gear: {
        state: "can_be_stored" as const,
        reason: "Not stored yet.",
        enable_action: {
          label: "Enable gear",
          impact: "Makes room for gear.",
          field: "has_gear",
          value: { kind: "bool" as const, value: true },
        },
      },
    };
    const rebased = rebaseRestoredDraft(
      record,
      { token: 1, schema_id: "squads", entity_id: "0", rev: 1, draft: stashed },
      availability,
    );
    expect(rebased.values.has_gear).toEqual({ kind: "bool", value: true });
    expect(rebased.values.gear).toEqual({ kind: "u16", value: 42 });
    expect([...rebased.dirtyFields].sort()).toEqual(["gear", "has_gear"]);
  });

  it("reports the active jumped RecordRef via onJumpedChange on jump and null on return", async () => {
    const onJumpedChange = vi.fn();
    const selfSchema: EntitySchema = {
      id: "nodes",
      label: "Nodes",
      fields: [
        {
          name: "next",
          label: "Next",
          field_type: { kind: "u16" },
          constraints: { min: 0, max: 10, readonly: false },
          display: { ...BASE_DISPLAY, link_schema: "nodes" },
        },
      ],
    };
    const selfClient: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        const { project_id, rev, entity_id } = params as Record<string, unknown>;
        if (command === "change_preview" || command === "entity_search") {
          throw { code: "UNKNOWN_COMMAND", message: "unused" };
        }
        return {
          project_id,
          rev,
          record: {
            schema_id: "nodes",
            id: String(entity_id),
            fields: { next: { kind: "u16", value: 1 } },
          },
          names: {},
          limits: {},
        };
      },
    };
    render(
      <SelectedRecord
        ready={{ ...readyAt(1), schemas: [selfSchema] }}
        schema={selfSchema}
        entityId="0"
        client={selfClient}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onJumpedChange={onJumpedChange}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Node 0"
      />,
    );
    await settle();
    fireEvent.click(screen.getByRole("button", { name: "Open 1" }));
    await settle();
    expect(onJumpedChange).toHaveBeenLastCalledWith({ schema_id: "nodes", id: "1" });
    fireEvent.click(screen.getByRole("button", { name: /Back to Node 0/ }));
    await settle();
    expect(onJumpedChange).toHaveBeenLastCalledWith(null);
  });

  it("opens a referencing record from RecordView.shared and returns without losing unsaved edits", async () => {
    const sharedClient: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        const { project_id, rev, list, edits } = params as Record<string, unknown>;
        if (command === "entity_search") {
          throw { code: "UNKNOWN_COMMAND", message: "unused" };
        }
        if (command === "entity_names") {
          const names =
            list === "roles"
              ? [{ value: 1, name: "Helmsman", detail: "Bridge" }]
              : [{ value: 2, name: "Bolt", detail: "Spark · 90" }];
          return { project_id, rev, list, names };
        }
        if (command === "change_preview") {
          const [edit] = edits as readonly { schema_id: string; entity_id: string }[];
          if (edit?.schema_id === "roles") {
            const view = {
              record: {
                schema_id: "roles",
                id: edit.entity_id,
                fields: {
                  name: { kind: "text", value: "Helmsman" },
                  power: { kind: "u8", value: 80 },
                  signature: { kind: "u16", value: 2 },
                },
              },
              names: { signature: "Bolt" },
              limits: {},
              outcome: null,
              shared: {
                text: "Used by 1 squad",
                records: [
                  { schema_id: "squads", id: "0" },
                  { schema_id: "disabled_table", id: "9" },
                ],
              },
            };
            return {
              project_id,
              rev,
              records: [
                {
                  schema_id: "roles",
                  entity_id: edit.entity_id,
                  label: "Helmsman",
                  before: view,
                  after: view,
                  notes: [],
                  error: null,
                },
              ],
            };
          }
          if (edit?.schema_id === "squads") {
            const view = {
              record: {
                schema_id: "squads",
                id: edit.entity_id,
                fields: {
                  title: { kind: "text", value: "Harbor Crew" },
                  role: { kind: "u16", value: 1 },
                  skills: { kind: "list", value: [{ kind: "u16", value: 2 }] },
                },
              },
              names: { role: "Helmsman", skills: "Bolt" },
              limits: {},
              outcome: null,
            };
            return {
              project_id,
              rev,
              records: [
                {
                  schema_id: "squads",
                  entity_id: edit.entity_id,
                  label: "Harbor Crew",
                  before: view,
                  after: view,
                  notes: [],
                  error: null,
                },
              ],
            };
          }
        }
        throw { code: "UNKNOWN_COMMAND", message: `unexpected ${command}` };
      },
    };

    render(
      <SelectedRecord
        ready={readyAt(1)}
        schema={ROLES_SCHEMA}
        entityId="1"
        client={sharedClient}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Helmsman"
      />,
    );
    await settle();

    // Edit the Role without saving.
    const roleName = screen.getByRole<HTMLInputElement>("textbox", { name: "Role name" });
    fireEvent.change(roleName, { target: { value: "Captain" } });
    expect(roleName.value).toBe("Captain");

    // Shared reach count and clickable referencing record appear in the existing .crt-result-said block.
    expect(screen.getByText("Used by 1 squad")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /disabled_table/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Squads 0" }));
    await settle();

    // Opened the referencing Squad record.
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Harbor Crew",
    );

    // Return to Role without losing the unsaved edit.
    fireEvent.click(screen.getByRole("button", { name: /Back to Helmsman/ }));
    await settle();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Role name" }).value).toBe(
      "Captain",
    );
  });

  it("surfaces a +N more note when RecordView.shared exceeds 24 referencing links", async () => {
    const manyRefs = Array.from({ length: 27 }, (_, i) => ({
      schema_id: "squads",
      id: String(i),
    }));
    const manyClient: StudioClient = {
      mode: "tauri",
      listCommands: async () => [],
      subscribeStudioEvents: () => () => {},
      invokeCommand: async (command, params) => {
        const { project_id, rev, list, edits } = params as Record<string, unknown>;
        if (command === "entity_search") throw { code: "UNKNOWN_COMMAND", message: "unused" };
        if (command === "entity_names") {
          const names =
            list === "roles"
              ? [{ value: 1, name: "Helmsman", detail: "Bridge" }]
              : [{ value: 2, name: "Bolt", detail: "Spark · 90" }];
          return { project_id, rev, list, names };
        }
        if (command === "change_preview") {
          const [edit] = edits as readonly { schema_id: string; entity_id: string }[];
          const view = {
            record: {
              schema_id: "roles",
              id: edit?.entity_id ?? "1",
              fields: {
                name: { kind: "text", value: "Helmsman" },
                power: { kind: "u8", value: 80 },
                signature: { kind: "u16", value: 2 },
              },
            },
            names: { signature: "Bolt" },
            limits: {},
            outcome: null,
            shared: {
              text: "Used by 27 squads",
              records: manyRefs,
            },
          };
          return {
            project_id,
            rev,
            records: [
              {
                schema_id: "roles",
                entity_id: edit?.entity_id ?? "1",
                label: "Helmsman",
                before: view,
                after: view,
                notes: [],
                error: null,
              },
            ],
          };
        }
        throw { code: "UNKNOWN_COMMAND", message: `unexpected ${command}` };
      },
    };

    render(
      <SelectedRecord
        ready={readyAt(1)}
        schema={ROLES_SCHEMA}
        entityId="1"
        client={manyClient}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title="Helmsman"
      />,
    );
    await settle();

    expect(screen.getByText("Used by 27 squads")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Squads 23" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Squads 24" })).toBeNull();
    expect(screen.getByText("+3 more")).toBeTruthy();
  });

  it("preserves edits on newly added sentinel member slots during rebaseRestoredDraft", () => {
    const memberSchema: EntitySchema = {
      id: "squads",
      label: "Squads",
      members: {
        label: "Crew",
        item_label: "Member",
        min_count: 1,
        max_count: 3,
        groups: [],
        order_field: "crew_order",
        new_slot_sentinel: 255,
        can_add: true,
        can_remove: true,
        can_reorder: true,
      },
      fields: [
        {
          name: "crew_order",
          label: "Order",
          field_type: {
            kind: "list",
            item_type: { kind: "u8" },
            item_constraints: { min: 0, max: 255, readonly: false },
            min_len: 1,
            max_len: 3,
          },
          constraints: { min: null, max: null, readonly: false },
        },
        {
          name: "crew_0_lvl",
          label: "Member 1 level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: { ...BASE_DISPLAY, member: 0 },
        },
        {
          name: "crew_1_lvl",
          label: "Member 2 level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: { ...BASE_DISPLAY, member: 1 },
        },
      ],
    };
    const record = {
      schema_id: "squads",
      id: "0",
      fields: {
        crew_order: { kind: "list" as const, value: [{ kind: "u8" as const, value: 0 }] },
        crew_0_lvl: { kind: "u8" as const, value: 12 },
      },
    };
    const stashed = {
      baseline: record.fields,
      values: {
        ...record.fields,
        crew_order: {
          kind: "list" as const,
          value: [
            { kind: "u8" as const, value: 0 },
            { kind: "u8" as const, value: 255 },
          ],
        },
        crew_1_lvl: { kind: "u8" as const, value: 42 },
      },
      dirtyFields: new Set(["crew_1_lvl", "crew_order"]),
    };
    const rebased = rebaseRestoredDraft(
      record,
      { token: 1, schema_id: "squads", entity_id: "0", rev: 1, draft: stashed },
      {},
      memberSchema,
    );
    expect(rebased.values.crew_1_lvl).toEqual({ kind: "u8", value: 42 });
    expect([...rebased.dirtyFields].sort()).toEqual(["crew_1_lvl", "crew_order"]);
  });
});
