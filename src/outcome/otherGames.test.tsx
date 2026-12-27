// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatProposalCard } from "../chat/ChatProposalCard";
import { SelectedRecord } from "../inspector/SelectedRecord";
import type { FieldValue } from "../inspector/model";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "../ipc/client";
import { parseProjectSnapshot, parseProposalList } from "../ipc/contracts";
import { GUILD_ITEMS, GUILD_SCHEMAS } from "../ipc/madeUpGuild";
import { HARBOUR_ITEMS, HARBOUR_SCHEMAS } from "../ipc/madeUpHarbour";
import type {
  DerivedValue,
  EntitySchema,
  FieldAvailability,
  FieldDescriptor,
  FieldDisplay,
  ProjectSnapshot,
  ProposalSummary,
} from "../ipc/types";
import { stubDrawing } from "../testing/fakePictures";
import type { NameEntry, RecordView } from "./model";

beforeEach(stubDrawing);
afterEach(cleanup);

const CLIENTS = {
  harbour: createPreviewStudioClient("harbour"),
  guild: createPreviewStudioClient("guild"),
};
/** Each made-up kind, with what the record list calls its record. */
const SCHEMAS = [...HARBOUR_SCHEMAS, ...GUILD_SCHEMAS];
const ITEMS = { ...HARBOUR_ITEMS, ...GUILD_ITEMS };
const KINDS = SCHEMAS.map((schema) => {
  const item = ITEMS[schema.id]?.[0] ?? { id: "", label: "" };
  const game = HARBOUR_SCHEMAS.includes(schema) ? ("harbour" as const) : ("guild" as const);
  return { kind: schema.label, schema, client: CLIENTS[game], ...item };
});

async function suggestionFor(id: string, client = CLIENTS.harbour): Promise<ProposalSummary> {
  const raw = await client.invokeCommand("proposal_list", { project_id: PREVIEW_PROJECT_ID });
  const parsed = parseProposalList(raw);
  const found = parsed.ok && parsed.value.find(({ patch_json }) => patch_json.includes(`"${id}"`));
  if (!found) throw new Error(`no suggestion for ${id}`);
  return found;
}

const showInChat = (proposal: ProposalSummary, client = CLIENTS.harbour) =>
  render(
    <ChatProposalCard
      client={client}
      projectId={PREVIEW_PROJECT_ID}
      headRev={0}
      romSize={undefined}
      proposal={proposal}
      schemas={SCHEMAS}
    />,
  );

/** Every part of the result that would draw as a gap. */
const gaps = () =>
  [...document.querySelectorAll(".crt-result-part")].filter(
    (part) => !part.textContent?.trim() && !part.querySelector("canvas"),
  );

describe("records that aren't built like a patrol", () => {
  it.each(KINDS)(
    "opens $kind in Records under its listed name",
    async ({ schema, client, id, label }) => {
      const raw = await client.invokeCommand("project_get", { project_id: PREVIEW_PROJECT_ID });
      const project = parseProjectSnapshot(raw);
      if (!project.ok) throw new Error(project.error);
      render(
        <SelectedRecord
          ready={{
            status: "ready",
            project: project.value,
            profileId: "made-up",
            schemas: SCHEMAS,
            proposals: [],
            resyncing: false,
          }}
          schema={schema}
          entityId={id}
          client={client}
          onReload={async () => {}}
          onBeforeCommit={(run) => run()}
          onNotify={() => {}}
          onUnsavedChange={() => {}}
          agentFocus={null}
          followAgent={false}
          title={null}
        />,
      );
      expect(await screen.findByRole("heading", { level: 3, name: label })).toBeTruthy();
      expect(gaps()).toEqual([]);
      expect(document.querySelectorAll(".crt-value-row")).toHaveLength(schema.fields.length);
    },
  );

  it.each(KINDS)("names $kind on a chat card as the list does", async ({ client, id, label }) => {
    showInChat(await suggestionFor(id, client), client);
    expect(await screen.findByText(/^\d+ changes?, nothing saved yet$/)).toBeTruthy();
    expect(document.querySelector(".crt-proposal-title")?.textContent).toBe(label);
    expect(gaps()).toEqual([]);
  });

  it("names a suggestion that was turned down as the list does", async () => {
    showInChat({ ...(await suggestionFor("door-0")), status: "rejected" });
    expect(await screen.findByText(/Suggestion for Cellar door/)).toBeTruthy();
  });

  it("shows a stat on a chat card as one line, with its name said once", async () => {
    showInChat(await suggestionFor("person-0", CLIENTS.guild), CLIENTS.guild);
    const result = within(await screen.findByRole("region", { name: "Result" }));
    const pace = result.getByText(/^Pace/).closest("li");
    expect(pace?.textContent).toMatch(/^Pace 35 → to -13/);
    expect(result.getAllByText(/^Pace/)).toHaveLength(1);
  });

  it("calls a choice the same in the result and in its row", async () => {
    showInChat(await suggestionFor("person-0", CLIENTS.guild), CLIENTS.guild);
    const result = within(await screen.findByRole("region", { name: "Result" }));
    const trade = result.getByText(/^Trade/).closest("li");
    expect(trade?.textContent).toBe("Trade Courier (0) → to Mason");
    const row = await screen.findByRole("combobox", { name: "Trade" });
    expect(row.textContent).toBe("Mason");
    expect(screen.getByRole("button", { name: "Put trade back to Courier (0)" })).toBeTruthy();
  });

  it("says On and Off for a switch", async () => {
    showInChat(await suggestionFor("door-0"));
    const old = await screen.findByRole("button", { name: "Put locked back to Off" });
    expect(within(old).getByText("Off", { exact: false })).toBeTruthy();
  });
});

const EMPTY_DISPLAY: FieldDisplay = {
  short_label: null,
  group: null,
  member: null,
  names: null,
  picture: null,
  technical: false,
};

const MADE_UP_SNAPSHOT: ProjectSnapshot = {
  project: {
    id: PREVIEW_PROJECT_ID,
    title: "Clean-room proof",
    base_blob_sha256: "0".repeat(64),
    head_rev: 0,
    created_at: 0,
  },
  header: {
    platform_id: "gba",
    title: "CLEANROOM",
    game_code: "TEST",
    maker_code: "00",
    version: 0,
    header_checksum_valid: true,
    rom_size: 32768,
    sha256: "0".repeat(64),
  },
  head_blob_sha256: "0".repeat(64),
  capabilities: [
    { kind: "entity_read", available: true, reason: null },
    { kind: "entity_edit", available: true, reason: null },
  ],
};

function makeGameClient(config: {
  readonly schema: EntitySchema;
  readonly entityId: string;
  readonly label: string;
  readonly initialFields: Readonly<Record<string, FieldValue>>;
  readonly nameLists: Readonly<Record<string, readonly NameEntry[]>>;
  readonly viewOf: (fields: Readonly<Record<string, FieldValue>>) => RecordView;
  readonly onPropose: (fields: Readonly<Record<string, FieldValue>>) => void;
}): StudioClient {
  let rev = 0;
  let stored = { ...config.initialFields };
  let lastProposal = 0;

  return {
    mode: "preview",
    async listCommands() {
      return [];
    },
    subscribeStudioEvents() {
      return () => {};
    },
    async invokeCommand(name, params) {
      switch (name) {
        case "project_get":
          return { ...MADE_UP_SNAPSHOT, project: { ...MADE_UP_SNAPSHOT.project, head_rev: rev } };
        case "entity_search":
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            schema_id: config.schema.id,
            items: [{ id: config.entityId, label: config.label }],
            total: 1,
            offset: 0,
            limit: 50,
            truncated: false,
            next_offset: null,
          };
        case "entity_names": {
          const list = String(params.list);
          const entries = config.nameLists[list] ?? [];
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            list,
            names: entries,
          };
        }
        case "entity_get": {
          const view = config.viewOf(stored);
          return {
            project_id: PREVIEW_PROJECT_ID,
            rev,
            record: view.record,
            names: view.names,
            limits: view.limits,
            availability: view.availability ?? {},
            derived: view.derived ?? [],
          };
        }
        case "change_preview": {
          const edits = (params.edits ?? []) as readonly {
            readonly schema_id: string;
            readonly entity_id: string;
            readonly fields: Readonly<Record<string, FieldValue>>;
          }[];
          const records = edits.map((edit) => {
            const before = config.viewOf(stored);
            const merged =
              Object.keys(edit.fields).length > 0 ? { ...stored, ...edit.fields } : stored;
            return {
              schema_id: edit.schema_id,
              entity_id: edit.entity_id,
              before,
              after: config.viewOf(merged),
              notes: [],
              error: null,
              edits: edit.fields,
            };
          });
          return { project_id: PREVIEW_PROJECT_ID, rev, records };
        }
        case "entity_propose": {
          const fields = params.fields as Readonly<Record<string, FieldValue>>;
          config.onPropose(fields);
          const id = `prop-${++lastProposal}`;
          stored = { ...stored, ...fields };
          return { id, status: "pending" };
        }
        case "changes_commit": {
          rev += 1;
          return { rev };
        }
        default:
          throw { code: "UNKNOWN_COMMAND", message: `Unsupported ${name}` };
      }
    },
  };
}

const CREW_LEADERS: readonly NameEntry[] = [
  { value: 0, name: "Captain Vance", detail: "Deck · +6 readiness" },
  { value: 1, name: "Quartermaster Oren", detail: "Logistics · +12 readiness" },
  { value: 2, name: "Bosun Keel", detail: "Rigging · +9 readiness" },
];
const CREW_ROLES: readonly NameEntry[] = [
  { value: 0, name: "Helmsman" },
  { value: 1, name: "Navigator" },
  { value: 2, name: "Rigger" },
  { value: 3, name: "Engineer" },
];
const CREW_GEAR: readonly NameEntry[] = [
  { value: 0, name: "None", detail: "Empty slot" },
  { value: 1, name: "Brass Compass", detail: "Nav · +4 readiness" },
  { value: 2, name: "Storm Lantern", detail: "Signal · +6 readiness" },
  { value: 3, name: "Iron Wrench", detail: "Repair · +5 readiness" },
  { value: 4, name: "Spyglass", detail: "Lookout · +8 readiness" },
];
// 16+ entries so OrderedListField opens SearchableList with NameEntry.detail metadata.
const CREW_SKILLS: readonly NameEntry[] = [
  { value: 1, name: "Grapple", detail: "Deck · Power 60" },
  { value: 2, name: "Patch Hull", detail: "Repair · Power 0" },
  { value: 3, name: "Flare Shot", detail: "Signal · Power 85" },
  { value: 4, name: "Helm Lock", detail: "Steer · Power 40" },
  { value: 5, name: "Storm Watch", detail: "Lookout · Power 50" },
  { value: 6, name: "Full Steam", detail: "Engine · Power 95" },
  ...Array.from({ length: 12 }, (_, i) => ({
    value: i + 7,
    name: `Drill ${i + 7}`,
    detail: `Crew · Power ${20 + i * 5}`,
  })),
];

function crewMemberFields(slot: number): readonly FieldDescriptor[] {
  const num = slot + 1;
  const memberDisplay = (
    shortLabel: string,
    memberGroup: string,
    names: string | null = null,
  ): FieldDisplay => ({
    ...EMPTY_DISPLAY,
    short_label: shortLabel,
    group: "Crew",
    member: slot,
    member_group: memberGroup,
    names,
  });
  // Intentionally declared out of group order to prove MemberSchema.groups governs rendering.
  return [
    {
      name: `crew_${slot}_gear`,
      label: `Member ${num} gear`,
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 4, readonly: false },
      display: memberDisplay("Gear", "Gear", "gear"),
    },
    {
      name: `crew_${slot}_spare_gear`,
      label: `Member ${num} spare gear`,
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 4, readonly: false },
      display: memberDisplay("Spare gear", "Gear", "gear"),
    },
    {
      name: `crew_${slot}_role`,
      label: `Member ${num} role`,
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 3, readonly: false },
      display: memberDisplay("Role", "Basics", "roles"),
    },
    {
      name: `crew_${slot}_skills`,
      label: `Member ${num} skills`,
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 18, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
        unique: true,
      },
      constraints: { min: null, max: null, readonly: false },
      display: memberDisplay("Skills", "Skills", "skills"),
    },
    {
      name: `crew_${slot}_proficiency`,
      label: `Member ${num} proficiency`,
      field_type: { kind: "scaled_int", storage: "u16", raw_max: 255, display_max: 31 },
      constraints: { min: null, max: null, readonly: false },
      display: memberDisplay("Proficiency", "Training"),
    },
    {
      name: `crew_${slot}_certs`,
      label: `Member ${num} certifications`,
      field_type: {
        kind: "bitset",
        bits: [
          { bit: 0, label: "Helm" },
          { bit: 1, label: "Rigging" },
          { bit: 2, label: "Signal" },
          { bit: 3, label: "Engine" },
        ],
        min_selected: 1,
        max_selected: 3,
      },
      constraints: { min: null, max: null, readonly: false },
      display: memberDisplay("Certifications", "Training"),
    },
    {
      name: `crew_${slot}_morale`,
      label: `Member ${num} morale`,
      field_type: { kind: "u8" },
      constraints: { min: null, max: null, readonly: true },
      display: memberDisplay("Morale", "Training"),
    },
  ];
}

const CREW_SCHEMA: EntitySchema = {
  id: "vessels",
  label: "Vessels",
  members: {
    label: "Crew",
    item_label: "Member",
    min_count: 1,
    max_count: 4,
    count_field: "crew_count",
    groups: ["Basics", "Skills", "Gear", "Training"],
  },
  fields: [
    {
      name: "leader",
      label: "Leader",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 2, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Command", names: "leaders" },
    },
    {
      name: "crew_count",
      label: "Crew size",
      field_type: { kind: "u8" },
      constraints: { min: 1, max: 4, readonly: false },
      display: { ...EMPTY_DISPLAY, short_label: "Size", group: "Crew" },
    },
    ...crewMemberFields(0),
    ...crewMemberFields(1),
  ],
};

function crewView(fields: Readonly<Record<string, FieldValue>>): RecordView {
  const leaderVal = fields.leader?.kind === "u8" ? fields.leader.value : 0;
  const leaderBonuses = [6, 12, 9];
  const gearBonuses = [0, 4, 6, 5, 8];
  const count = fields.crew_count?.kind === "u8" ? fields.crew_count.value : 2;
  const availability: Record<string, FieldAvailability> = {};
  const derived: DerivedValue[] = [];
  const names: Record<string, string> = {
    leader: CREW_LEADERS[leaderVal]?.name ?? "Unknown",
  };
  const members = [];

  for (let slot = 0; slot < count; slot++) {
    const roleField = fields[`crew_${slot}_role`];
    const gearField = fields[`crew_${slot}_gear`];
    const profField = fields[`crew_${slot}_proficiency`];
    const certField = fields[`crew_${slot}_certs`];
    const skillsField = fields[`crew_${slot}_skills`];

    const roleIdx = roleField?.kind === "u8" ? roleField.value : 0;
    const gearIdx = gearField?.kind === "u8" ? gearField.value : 0;
    const profDisplay = profField?.kind === "scaled_int" ? (profField.value.display ?? 0) : 0;
    const certMask = certField?.kind === "bitset" ? certField.value : 0;
    const certCount = [0, 1, 2, 3].filter((b) => (certMask & (1 << b)) !== 0).length;
    const skillIds =
      skillsField?.kind === "list"
        ? skillsField.value.flatMap((v) => (v.kind === "u16" && v.value > 0 ? [v.value] : []))
        : [];
    const roleName = CREW_ROLES[roleIdx]?.name ?? "Unknown";
    const gearName = CREW_GEAR[gearIdx]?.name ?? "None";
    names[`crew_${slot}_role`] = roleName;
    names[`crew_${slot}_gear`] = gearName;
    names[`crew_${slot}_skills`] = skillIds
      .map((id) => CREW_SKILLS.find((s) => s.value === id)?.name ?? String(id))
      .join(", ");

    availability[`crew_${slot}_spare_gear`] = {
      state: "can_be_stored",
      reason: "This hull layout has no second gear locker yet.",
    };
    availability[`crew_${slot}_morale`] = {
      state: "not_stored",
      reason: "Always worked out from leader, gear, and skills.",
    };

    const readiness =
      (leaderBonuses[leaderVal] ?? 0) +
      (gearBonuses[gearIdx] ?? 0) +
      profDisplay +
      skillIds.length * 4 +
      certCount * 3;
    derived.push({
      id: `crew_${slot}_readiness`,
      label: "Readiness",
      value: String(readiness),
      member: slot,
      group: "Training",
      reason: "Worked out from leader, gear, proficiency, certifications, and skills.",
      decided_by: [
        { kind: "field", field: "leader", label: "Leader" },
        { kind: "field", field: `crew_${slot}_gear`, label: "Gear" },
        { kind: "field", field: `crew_${slot}_proficiency`, label: "Proficiency" },
        { kind: "field", field: `crew_${slot}_certs`, label: "Certifications" },
        { kind: "field", field: `crew_${slot}_skills`, label: "Skills" },
      ],
    });
    members.push({
      picture: null,
      title: { text: roleName, field: `crew_${slot}_role`, label: null },
      details: [{ text: `Prof ${profDisplay}/31`, field: `crew_${slot}_proficiency`, label: null }],
      summary: `${gearName} · ${skillIds.length} skills`,
    });
  }

  return {
    record: { schema_id: "vessels", id: "0", fields },
    names,
    limits: {},
    availability,
    derived,
    outcome: {
      main: {
        picture: null,
        title: { text: "Kestrel", field: null, label: null },
        details: [
          { text: names.leader ?? "", field: "leader", label: "Leader" },
          { text: `${count} aboard`, field: "crew_count", label: "Crew" },
        ],
      },
      members,
    },
  };
}

const RACING_CARS: readonly NameEntry[] = [
  { value: 0, name: "Falcon GT", detail: "Rear-drive · Base +4" },
  { value: 1, name: "Vortex R", detail: "Mid-engine · Base -6" },
];
const RACING_PARTS: readonly NameEntry[] = [
  { value: 1, name: "Soft Slicks", detail: "Grip +12 · Weight +2" },
  { value: 2, name: "Carbon Wing", detail: "Grip +15 · Weight +4" },
  { value: 3, name: "Light Flywheel", detail: "Grip +4 · Weight -6" },
  { value: 4, name: "Ceramic Brakes", detail: "Grip +9 · Weight -3" },
  { value: 5, name: "Roll Cage", detail: "Grip +3 · Weight +8" },
  { value: 6, name: "Titanium Exhaust", detail: "Grip +5 · Weight -5" },
  ...Array.from({ length: 12 }, (_, i) => ({
    value: i + 7,
    name: `Aero Kit ${i + 7}`,
    detail: `Grip +${i + 1} · Weight +1`,
  })),
];
const PART_DELTAS: Readonly<Record<number, number>> = {
  1: 10,
  2: 11,
  3: 10,
  4: 12,
  5: -5,
  6: 10,
};

const RACING_SCHEMA: EntitySchema = {
  id: "entries",
  label: "Race Entries",
  fields: [
    {
      name: "driver",
      label: "Driver",
      field_type: { kind: "text", max_len: 16 },
      constraints: { min: null, max: null, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Entry" },
    },
    {
      name: "car",
      label: "Car",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 1, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Entry", names: "cars" },
    },
    {
      name: "parts",
      label: "Installed parts",
      field_type: {
        kind: "list",
        item_type: { kind: "u16" },
        item_constraints: { min: 1, max: 18, readonly: false },
        min_len: 1,
        max_len: 4,
        empty_value: { kind: "u16", value: 0 },
        gapless: true,
        unique: true,
      },
      constraints: { min: null, max: null, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Setup", names: "parts" },
    },
    {
      name: "camber",
      label: "Camber",
      field_type: { kind: "i8" },
      constraints: { min: -15, max: 15, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Handling" },
    },
    {
      name: "aero_bias",
      label: "Aero bias",
      field_type: { kind: "i16" },
      constraints: { min: -400, max: 400, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Handling" },
    },
    {
      name: "suspension_offset",
      label: "Suspension offset",
      field_type: { kind: "i32" },
      constraints: { min: -100_000, max: 100_000, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Handling" },
    },
    {
      name: "pit_limiter",
      label: "Pit limiter",
      field_type: { kind: "bool" },
      constraints: { min: null, max: null, readonly: false },
      display: { ...EMPTY_DISPLAY, group: "Electronics" },
    },
    {
      name: "track_grip",
      label: "Track grip",
      field_type: { kind: "u8" },
      constraints: { min: null, max: null, readonly: true },
      display: { ...EMPTY_DISPLAY, group: "Handling" },
    },
  ],
};

function racingView(fields: Readonly<Record<string, FieldValue>>): RecordView {
  const carVal = fields.car?.kind === "u8" ? fields.car.value : 0;
  const carBase = carVal === 0 ? 4 : -6;
  const partIds =
    fields.parts?.kind === "list"
      ? fields.parts.value.flatMap((v) => (v.kind === "u16" && v.value > 0 ? [v.value] : []))
      : [];
  const partsDelta = partIds.reduce((sum, id) => sum + (PART_DELTAS[id] ?? 0), 0);
  const camber = fields.camber?.kind === "i8" ? fields.camber.value : 0;
  const aero = fields.aero_bias?.kind === "i16" ? fields.aero_bias.value : 0;
  const suspension = fields.suspension_offset?.kind === "i32" ? fields.suspension_offset.value : 0;
  const pitLimiter = fields.pit_limiter?.kind === "bool" ? fields.pit_limiter.value : false;
  const score =
    carBase +
    partsDelta +
    camber +
    Math.trunc(aero / 10) +
    Math.trunc(suspension / 1000) +
    (pitLimiter ? -15 : 0);
  const signed = score >= 0 ? `+${score}` : String(score);
  const feel = score < -10 ? "Oversteer" : score > 10 ? "Understeer" : "Balanced";
  const carName = RACING_CARS[carVal]?.name ?? "Unknown";

  return {
    record: { schema_id: "entries", id: "0", fields },
    names: {
      car: carName,
      parts: partIds
        .map((id) => RACING_PARTS.find((p) => p.value === id)?.name ?? String(id))
        .join(", "),
    },
    limits: {},
    availability: {
      track_grip: {
        state: "not_stored",
        reason: "Set by each circuit's weather table, not on the car entry.",
      },
    },
    derived: [
      {
        id: "lap_balance",
        label: "Lap balance",
        value: `${signed} (${feel})`,
        group: "Handling",
        reason: "Worked out from car, installed parts, handling numbers, and pit limiter.",
        decided_by: [
          { kind: "field", field: "parts", label: "Installed parts" },
          { kind: "field", field: "camber", label: "Camber" },
          { kind: "field", field: "suspension_offset", label: "Suspension offset" },
          { kind: "field", field: "pit_limiter", label: "Pit limiter" },
        ],
      },
    ],
    outcome: {
      main: {
        picture: null,
        title: { text: "Sora Lind — Falcon GT", field: null, label: null },
        details: [
          { text: carName, field: "car", label: "Car" },
          { text: `${partIds.length} fitted`, field: "parts", label: "Parts" },
          { text: pitLimiter ? "On" : "Off", field: "pit_limiter", label: "Pit limiter" },
        ],
      },
      members: [],
    },
  };
}

describe("game-agnostic crew and racing records with zero production src edits", () => {
  it("renders, expands, edits, updates derived values, and stages edits for the crew game", async () => {
    const proposed = vi.fn();
    const initialFields: Readonly<Record<string, FieldValue>> = {
      leader: { kind: "u8", value: 0 },
      crew_count: { kind: "u8", value: 2 },
      crew_0_role: { kind: "u8", value: 0 },
      crew_0_gear: { kind: "u8", value: 1 },
      crew_0_proficiency: { kind: "scaled_int", value: { display: 12, raw: 100 } },
      crew_0_certs: { kind: "bitset", value: 0b0011 },
      crew_0_skills: {
        kind: "list",
        value: [
          { kind: "u16", value: 1 },
          { kind: "u16", value: 2 },
        ],
      },
      crew_1_role: { kind: "u8", value: 1 },
      crew_1_gear: { kind: "u8", value: 2 },
      crew_1_proficiency: { kind: "scaled_int", value: { display: 20, raw: 165 } },
      crew_1_certs: { kind: "bitset", value: 0b0100 },
      crew_1_skills: {
        kind: "list",
        value: [
          { kind: "u16", value: 3 },
          { kind: "u16", value: 5 },
        ],
      },
    };
    const client = makeGameClient({
      schema: CREW_SCHEMA,
      entityId: "0",
      label: "Kestrel",
      initialFields,
      nameLists: {
        leaders: CREW_LEADERS,
        roles: CREW_ROLES,
        gear: CREW_GEAR,
        skills: CREW_SKILLS,
      },
      viewOf: crewView,
      onPropose: proposed,
    });

    render(
      <SelectedRecord
        ready={{
          status: "ready",
          project: MADE_UP_SNAPSHOT,
          profileId: "crew",
          schemas: [CREW_SCHEMA],
          proposals: [],
          resyncing: false,
        }}
        schema={CREW_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title={null}
      />,
    );

    expect(await screen.findByRole("heading", { level: 3, name: "Kestrel" })).toBeTruthy();

    // MemberAccordion renders one open member with profile-ordered sub-groups.
    const firstMember = screen.getByRole("button", { name: /1\. Helmsman/ });
    const secondMember = screen.getByRole("button", { name: /2\. Navigator/ });
    expect(firstMember.getAttribute("aria-expanded")).toBe("true");
    expect(secondMember.getAttribute("aria-expanded")).toBe("false");
    expect(secondMember.textContent).toContain("Storm Lantern · 2 skills");

    const panel1 = document.getElementById(firstMember.getAttribute("aria-controls") ?? "");
    const groupHeadings = within(panel1 as HTMLElement)
      .getAllByRole("heading", { level: 5 })
      .map((h) => h.textContent);
    expect(groupHeadings.slice(0, 4)).toEqual(["Basics", "Skills", "Gear", "Training"]);

    // CanBeStored and NotStored rows sit on matte stone, never clear glass.
    const spareRow = document.querySelector('[data-field="crew_0_spare_gear"]');
    const moraleRow = document.querySelector('[data-field="crew_0_morale"]');
    expect(spareRow?.getAttribute("data-availability")).toBe("can_be_stored");
    expect(moraleRow?.getAttribute("data-availability")).toBe("not_stored");
    expect(spareRow?.getAttribute("data-state")).not.toBe("proposed");
    expect(moraleRow?.getAttribute("data-state")).not.toBe("proposed");
    expect(
      within(panel1 as HTMLElement).getByText("This hull layout has no second gear locker yet."),
    ).toBeTruthy();
    expect(
      within(panel1 as HTMLElement).getByText("Always worked out from leader, gear, and skills."),
    ).toBeTruthy();

    // Switching accordion members works and preserves one-open-at-a-time.
    fireEvent.click(secondMember);
    expect(firstMember.getAttribute("aria-expanded")).toBe("false");
    expect(secondMember.getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(firstMember);
    expect(firstMember.getAttribute("aria-expanded")).toBe("true");

    // Edit ScaledIntBox (Proficiency: 12 -> 24), BitsetField (toggle Engine), and OrderedListField (Skills).
    const profInput = screen.getByRole<HTMLInputElement>("textbox", { name: "Proficiency" });
    expect(profInput.value).toBe("12");
    fireEvent.change(profInput, { target: { value: "24" } });
    fireEvent.blur(profInput);

    fireEvent.click(screen.getByRole("switch", { name: "Engine" }));

    // OrderedListField shows NameEntry.detail in SearchableList and supports reordering + adding.
    const skillRows = within(panel1 as HTMLElement).getAllByRole("listitem");
    expect(skillRows).toHaveLength(2);
    const firstSkillCombo = within(skillRows[0] as HTMLElement).getByRole<HTMLInputElement>(
      "combobox",
    );
    fireEvent.focus(firstSkillCombo);
    fireEvent.input(firstSkillCombo, { target: { value: "Power 95" }, inputType: "insertText" });
    const fullSteam = await screen.findByRole("option", { name: /Full Steam.*Engine · Power 95/ });
    fireEvent.click(fullSteam);
    fireEvent.click(within(panel1 as HTMLElement).getByRole("button", { name: /Add/ }));

    // DerivedSection updates Readiness live in Now -> After (36 -> 55: +12 prof, +3 cert, +4 skill).
    await waitFor(() => {
      const derivedRow = document.querySelector('[data-derived-id="crew_0_readiness"]');
      expect(derivedRow?.getAttribute("data-changed")).toBe("true");
      expect(derivedRow?.textContent).toContain("36");
      expect(derivedRow?.textContent).toContain("55");
    });

    // Stage and commit edits cleanly through Save.
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(proposed).toHaveBeenCalledTimes(1));
    const staged = proposed.mock.calls[0]?.[0] as Readonly<Record<string, FieldValue>>;
    expect(staged.crew_0_proficiency).toEqual({ kind: "scaled_int", value: { display: 24 } });
    expect(staged.crew_0_certs).toEqual({ kind: "bitset", value: 0b1011 });
    expect(staged.crew_0_skills?.kind).toBe("list");
    expect(gaps()).toEqual([]);
  });

  it("renders, edits negative handling numbers, parts list, 16-bit bitfield bool, and derived balance for the racing game", async () => {
    const proposed = vi.fn();
    const initialFields: Readonly<Record<string, FieldValue>> = {
      driver: { kind: "text", value: "Sora Lind" },
      car: { kind: "u8", value: 0 },
      parts: {
        kind: "list",
        value: [
          { kind: "u16", value: 1 },
          { kind: "u16", value: 5 },
        ],
      },
      camber: { kind: "i8", value: -4 },
      aero_bias: { kind: "i16", value: -120 },
      suspension_offset: { kind: "i32", value: -42_000 },
      pit_limiter: { kind: "bool", value: false },
    };
    const client = makeGameClient({
      schema: RACING_SCHEMA,
      entityId: "0",
      label: "Sora Lind — Falcon GT",
      initialFields,
      nameLists: { cars: RACING_CARS, parts: RACING_PARTS },
      viewOf: racingView,
      onPropose: proposed,
    });

    render(
      <SelectedRecord
        ready={{
          status: "ready",
          project: MADE_UP_SNAPSHOT,
          profileId: "racing",
          schemas: [RACING_SCHEMA],
          proposals: [],
          resyncing: false,
        }}
        schema={RACING_SCHEMA}
        entityId="0"
        client={client}
        onReload={async () => {}}
        onBeforeCommit={(run) => run()}
        onNotify={() => {}}
        onUnsavedChange={() => {}}
        agentFocus={null}
        followAgent={false}
        title={null}
      />,
    );

    expect(
      await screen.findByRole("heading", { level: 3, name: "Sora Lind — Falcon GT" }),
    ).toBeTruthy();

    // Non-RPG record uses flat groups with zero member accordion triggers.
    expect(document.querySelector(".crt-member-accordion")).toBeNull();
    expect(screen.getByRole("group", { name: "Handling" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Electronics" })).toBeTruthy();

    // NotStored row sits on matte stone, never clear glass.
    const gripRow = document.querySelector('[data-field="track_grip"]');
    expect(gripRow?.getAttribute("data-availability")).toBe("not_stored");
    expect(gripRow?.getAttribute("data-state")).not.toBe("proposed");

    // Negative i8 / i16 / i32 handling values render accurately.
    const camber = screen.getByRole<HTMLInputElement>("textbox", { name: "Camber" });
    const aero = screen.getByRole<HTMLInputElement>("textbox", { name: "Aero bias" });
    const suspension = screen.getByRole<HTMLInputElement>("textbox", {
      name: "Suspension offset",
    });
    expect([camber.value, aero.value, suspension.value]).toEqual(["-4", "-120", "-42,000"]);

    // Edit negative i32, reorder parts list, and toggle 16-bit bitfield Pit limiter.
    fireEvent.change(suspension, { target: { value: "-12000" } });
    fireEvent.blur(suspension);
    fireEvent.click(screen.getByRole("button", { name: "Move item 2 up" }));
    fireEvent.click(screen.getByRole("switch", { name: "Pit limiter" }));

    // DerivedSection updates Lap balance live in Now -> After (-49 Oversteer -> -34 Oversteer).
    await waitFor(() => {
      const balance = document.querySelector('[data-derived-id="lap_balance"]');
      expect(balance?.getAttribute("data-changed")).toBe("true");
      expect(balance?.textContent).toContain("-49 (Oversteer)");
      expect(balance?.textContent).toContain("-34 (Oversteer)");
    });

    // Stage and commit edits cleanly through Save.
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(proposed).toHaveBeenCalledTimes(1));
    const staged = proposed.mock.calls[0]?.[0] as Readonly<Record<string, FieldValue>>;
    expect(staged.suspension_offset).toEqual({ kind: "i32", value: -12_000 });
    expect(staged.pit_limiter).toEqual({ kind: "bool", value: true });
    expect(staged.parts).toEqual({
      kind: "list",
      value: [
        { kind: "u16", value: 5 },
        { kind: "u16", value: 1 },
      ],
    });
    expect(gaps()).toEqual([]);
  });
});
