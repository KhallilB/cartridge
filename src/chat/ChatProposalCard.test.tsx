// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { APPROVED_WITH_EDITS } from "../approvals/ProposalCard";
import type { FieldValue } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import {
  PATROL,
  PATROL_NAMES,
  PATROL_SCHEMA,
  patrolError,
  patrolNotes,
  patrolView,
  previewMadeUp,
} from "../ipc/madeUpPatrols";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ChatProposalCard, type ChatProposalCardProps } from "./ChatProposalCard";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Fields = Readonly<Record<string, FieldValue>>;
const u8 = (value: number): FieldValue => ({ kind: "u8", value });
const text = (value: string): FieldValue => ({ kind: "text", value });
const NAMES = ["MARA", "BRAN", "ODA", "PELL", "RUE"];
/** Five patrols, alike except for their leaders. */
const PATROLS: Readonly<Record<string, Fields>> = Object.fromEntries(
  NAMES.map((name, i) => [`${i}`, { ...(PATROL.fields as Fields), name: text(name) }]),
);
/** A patrol's rank and badge as one stored number, which an older suggestion could change. */
const STAMP = "stamp";
const SCHEMA: EntitySchema = {
  ...PATROL_SCHEMA,
  fields: [
    ...PATROL_SCHEMA.fields,
    {
      name: STAMP,
      label: "Rank and badge",
      field_type: { kind: "u8" },
      constraints: { min: null, max: null, readonly: true },
    },
  ],
};

interface StudioOptions {
  /** Each version's patrols, from the original on. */
  readonly versions?: readonly Readonly<Record<string, Fields>>[];
  /** Answers instead of the studio when it returns something. */
  readonly answer?: (name: string, params: Record<string, unknown>) => unknown;
}

function makeStudio({ versions = [PATROLS], answer }: StudioOptions = {}) {
  const invoke = vi.fn<StudioClient["invokeCommand"]>(async (name, params) => {
    const own = await answer?.(name, params);
    if (own !== undefined) return own;
    const { project_id, rev } = params;
    if (name === "change_preview") {
      const find = (schema_id: string, id: string) => {
        const fields = versions[Number(rev)]?.[id];
        if (fields) return { schema_id, id, fields };
        throw { code: "INVALID_PARAMS", message: `There is no record ${id} in Patrols` };
      };
      const records = previewMadeUp(params.edits, find, () => ({
        view: patrolView,
        error: (after, changes) =>
          STAMP in changes ? "Rank and badge: can't be changed" : patrolError(after, changes),
        notes: patrolNotes,
      }));
      return { project_id, rev, records };
    }
    if (name === "entity_names") {
      const names = (PATROL_NAMES[String(params.list)] ?? []).map((n, value) => ({
        value,
        name: n,
      }));
      return { project_id, rev, list: params.list, names };
    }
    if (name === "entity_get_batch") {
      const ids = params.entity_ids as readonly string[];
      const records = ids.flatMap((id) => {
        const fields = versions[Number(rev)]?.[id];
        return fields ? [{ schema_id: "patrols", id, fields }] : [];
      });
      return { project_id, rev, records };
    }
    if (/propose$/.test(name)) return { id: "prop-edited" };
    if (name === "changes_commit") return { rev: versions.length };
    return {};
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke,
    subscribeStudioEvents: () => () => {},
  };
  /** What was sent to change the project, in order. */
  const sent = () => invoke.mock.calls.filter(([name]) => /propose$|^changes_/.test(name));
  return { client, invoke, sent };
}

const PATCHES = [{ offset: 16, bytes: [3] }];

function suggest(
  edits: Readonly<Record<string, Fields>>,
  overrides: Partial<ProposalSummary> = {},
): ProposalSummary {
  const records = Object.entries(edits);
  const [[id, fields] = ["0", {}]] = records;
  const detail =
    records.length === 1
      ? { schema_id: "patrols", entity_id: id, fields }
      : { edits: records.map(([id, changes]) => ({ schema_id: "patrols", id, changes })) };
  return {
    id: "prop-1",
    project_id: "proj-1",
    request_id: "req-1",
    expected_revision: 0,
    patch_json: JSON.stringify({ kind: "byte_patches", patches: PATCHES, ...detail }),
    status: "pending",
    reject_reason: null,
    expires_at: 0,
    created_at: 100,
    ...overrides,
  };
}

function show(
  proposal: ProposalSummary,
  { client }: Pick<ReturnType<typeof makeStudio>, "client"> = makeStudio(),
  props: Partial<ChatProposalCardProps> = {},
) {
  const card = (p: ProposalSummary) => (
    <ChatProposalCard
      client={client}
      projectId="proj-1"
      headRev={0}
      schemas={[SCHEMA]}
      proposal={p}
      {...props}
    />
  );
  const { rerender } = render(card(proposal));
  return { update: (next: ProposalSummary) => rerender(card(next)) };
}

const result = async (scope = within(document.body)) =>
  within(await scope.findByRole("region", { name: "Result" }));
const side = async (caption: string) =>
  within(await (await result()).findByRole("figure", { name: caption }));
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const rows = () =>
  [...document.querySelectorAll<HTMLElement>(".crt-value-row")].map((row) => row.dataset.field);
const row = (field: string) =>
  document.querySelector<HTMLElement>(`.crt-value-row[data-field="${field}"]`) as HTMLElement;
const type = (label: string, value: string, scope = within(document.body)) =>
  fireEvent.change(scope.getByRole("textbox", { name: label }), { target: { value } });
const LEVEL = { level_0: u8(20) };

describe("ChatProposalCard", () => {
  it("shows the result and only the values the agent changed", async () => {
    // Carts already holds 1, so that isn't a change.
    show(suggest({ 0: { rank: u8(3), badge: u8(3), ...LEVEL, carts: u8(1) } }));
    expect((await side("Now")).getByText("CAPTAIN MARA")).toBeTruthy();
    expect((await side("After")).getByText("WARDEN MARA")).toBeTruthy();
    expect((await side("After")).getByText("Lv 20")).toBeTruthy();
    expect(rows()).toEqual(["rank", "badge", "level_0"]);
    expect(row("rank").dataset.state).toBe("proposed");
    expect(screen.getByRole("button", { name: "Put rank back to Captain" })).toBeTruthy();
    expect(screen.getByText("3 changes, nothing saved yet")).toBeTruthy();
    expect(screen.getByRole("article", { name: "Suggestion for MARA" })).toBeTruthy();
  });

  it("shows a note under its value, and can use what it offers", async () => {
    const studio = makeStudio();
    show(suggest({ 0: { rank: u8(3) } }), studio);
    expect(await screen.findByText(/Still the Crown badge/)).toBeTruthy();
    expect(rows()).toEqual(["rank", "badge"]);

    fireEvent.click(button("Use Key"));
    await waitFor(() => expect(screen.queryByText(/Still the Crown badge/)).toBeNull());
    expect(row("badge").dataset.state).toBe("proposed");
    fireEvent.click(button("Approve with edits"));
    await waitFor(() => expect(studio.sent()).toHaveLength(3));
    expect(studio.sent()[0]?.[1].fields).toEqual({ rank: u8(3), badge: u8(3) });
  });

  it("follows a value changed before approving, and says Approve with edits", async () => {
    const studio = makeStudio();
    const onCommitted = vi.fn();
    show(suggest({ 0: LEVEL }), studio, { onCommitted });
    await side("After");
    expect(button("Approve")).toBeTruthy();

    type("Level", "33");
    // Pressed before After has caught up, so it waits for it.
    fireEvent.click(button("Approve with edits"));
    expect(studio.sent()).toEqual([]);
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(1));
    expect((await side("After")).getByText("Lv 33")).toBeTruthy();
    expect(studio.sent().map(([name, p]) => [name, p.fields ?? p.proposal_id])).toEqual([
      ["entity_propose", { level_0: u8(33) }],
      ["changes_commit", "prop-edited"],
      ["changes_reject", "prop-1"],
    ]);
  });

  it("goes back to a plain Approve once the agent's own value is back", async () => {
    const studio = makeStudio();
    show(suggest({ 0: LEVEL }), studio);
    await side("After");
    type("Level", "33");
    type("Level", "20");
    fireEvent.click(button("Approve"));
    await waitFor(() => expect(studio.sent()).toHaveLength(1));
    expect(studio.sent()[0]).toEqual([
      "changes_commit",
      { project_id: "proj-1", proposal_id: "prop-1" },
    ]);
  });

  it("has nothing to approve once every value is put back", async () => {
    show(suggest({ 0: LEVEL }));
    await side("After");
    fireEvent.click(button("Put level back to 12"));
    await waitFor(() => expect(screen.getByText("No changes")).toBeTruthy());
    expect(rows()).toEqual(["level_0"]);
    expect(button("Approve with edits").disabled).toBe(true);
  });

  it("approves edits to several records as one suggestion", async () => {
    const studio = makeStudio();
    const onCommitted = vi.fn();
    show(suggest({ 0: LEVEL, 1: { rank: u8(1) } }), studio, { onCommitted });
    const mara = within(await screen.findByRole("group", { name: "MARA" }));
    expect((await result(mara)).getByText("Lv 20")).toBeTruthy();
    type("Level", "33", mara);
    fireEvent.click(button("Approve with edits"));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(1));
    expect(studio.sent().map(([name]) => name)).toEqual([
      "entity_batch_propose",
      "changes_commit",
      "changes_reject",
    ]);
    expect(studio.sent()[0]?.[1]).toMatchObject({
      project_id: "proj-1",
      expected_revision: 0,
      edits: [
        { schema_id: "patrols", entity_id: "0", fields: { level_0: u8(33) } },
        { schema_id: "patrols", entity_id: "1", fields: { rank: u8(1) } },
      ],
    });
  });

  it("leaves out a removed member's value, as After does", async () => {
    const studio = makeStudio();
    show(suggest({ 0: { size: u8(2), rank: u8(3), level_1: u8(30) } }), studio);
    await side("After");
    expect(rows()).toEqual(["rank", "badge", "level_1"]);
    cleanup();

    show(suggest({ 0: { size: u8(1) }, 1: LEVEL }), studio);
    const mara = within(await screen.findByRole("group", { name: "MARA" }));
    expect((await result(mara)).getAllByText(/^Lv /)).toHaveLength(3);
  });

  it("folds more than three records and says how many", async () => {
    show(suggest(Object.fromEntries(NAMES.map((_, i) => [i, LEVEL]))));
    const groups = () => screen.getAllByRole("region", { name: "Result" }).length;
    await screen.findByRole("group", { name: "MARA" });
    expect(groups()).toBe(3);
    expect(screen.getByText("5 changes, nothing saved yet")).toBeTruthy();
    fireEvent.click(button("Show 2 more records"));
    expect(groups()).toBe(5);
    expect(screen.getByRole("group", { name: "RUE" })).toBeTruthy();
    fireEvent.click(button("Show fewer records"));
    expect(groups()).toBe(3);
  });

  it("keeps the right Before and After once newer versions exist", async () => {
    const newer = { ...PATROLS, 0: { ...PATROLS[0], rank: u8(0), level_0: u8(50) } };
    const studio = makeStudio({ versions: [PATROLS, PATROLS, newer] });
    const proposal = suggest({ 0: LEVEL }, { status: "committed", expected_revision: 1 });
    show(proposal, studio, { headRev: 2 });
    expect((await side("Before")).getByText("CAPTAIN MARA")).toBeTruthy();
    expect((await side("Before")).getByText("Lv 12")).toBeTruthy();
    expect((await side("After")).getByText("Lv 20")).toBeTruthy();
    const read = studio.invoke.mock.calls.filter(([, p]) => "rev" in p);
    expect(new Set(read.map(([, p]) => p.rev))).toEqual(new Set([1]));
  });

  it("shows plain labels and was … after approval", async () => {
    const proposal = suggest({ 0: { rank: u8(3), ...LEVEL } });
    const { update } = show(proposal);
    await side("After");
    const card = screen.getByRole("article");
    expect(card.hasAttribute("data-just-saved")).toBe(false);
    update({ ...proposal, status: "committed" });

    expect((await side("Before")).getByText("CAPTAIN MARA")).toBeTruthy();
    expect(row("rank").textContent).toBe("RankWardenwas Captain");
    expect(row("level_0").textContent).toBe("Level20was 12");
    // A note is about what to do next, and that is decided.
    expect(rows()).toEqual(["rank", "level_0"]);
    expect(screen.getByText("2 changes, saved")).toBeTruthy();
    expect(screen.queryAllByRole("button")).toEqual([]);
    expect(screen.queryAllByRole("textbox")).toEqual([]);
    // Colour fills it only when it is approved on screen, not each time it is shown.
    expect(card.hasAttribute("data-just-saved")).toBe(true);
    cleanup();
    show({ ...proposal, status: "committed" });
    await side("Before");
    expect(screen.getByRole("article").hasAttribute("data-just-saved")).toBe(false);
  });

  it("can't be edited or approved when out of date, and says why", async () => {
    show(suggest({ 0: LEVEL }), makeStudio(), { headRev: 2 });
    expect((await side("After")).getByText("Lv 20")).toBeTruthy();
    expect(screen.getByText(/^Out of date: made for Original, the game is now v2/)).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Level" }).readOnly).toBe(true);
    expect(button("Put level back to 12").disabled).toBe(true);
    expect((await side("After")).queryAllByRole("button")).toEqual([]);
    expect(button("Approve").disabled).toBe(true);
    expect(button("Reject").disabled).toBe(false);
  });

  it("can't be approved while one of its records is refused, and says which and why", async () => {
    show(
      suggest(Object.fromEntries(NAMES.map((_, i) => [i, { name: text(i === 4 ? "@" : "A") }]))),
    );
    // It is folded away, so the card itself has to say so.
    const why = "RUE: Name: can't use the character '@'";
    expect((await screen.findByText(`${why}.`)).closest('[role="status"]')).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
    fireEvent.click(button("Show 2 more records"));
    const rue = within(screen.getByRole("group", { name: "RUE" }));
    type("Name", "RUTH", rue);
    await waitFor(() => expect(button("Approve with edits").disabled).toBe(false));
    expect(screen.queryByText(`${why}.`)).toBeNull();
  });

  it("can't be approved with a value past its limit", async () => {
    show(suggest({ 0: LEVEL }));
    await side("After");
    type("Level", "200");
    expect(await within(row("level_0")).findByText(/Must be between 1 and 100/)).toBeTruthy();
    expect(button("Approve with edits").disabled).toBe(true);
  });

  it("says why it can't be shown when a record is gone, and can still be rejected", async () => {
    const studio = makeStudio();
    const onCommitted = vi.fn();
    show(suggest({ 0: LEVEL, 77: LEVEL }), studio, { onCommitted });
    expect(await screen.findByText(/There is no record 77 in Patrols/)).toBeTruthy();
    // What it would change stays readable.
    const mara = within(await screen.findByRole("group", { name: "MARA" }));
    expect(mara.getByRole<HTMLInputElement>("textbox", { name: "Level" }).value).toBe("20");
    expect(screen.getByRole("group", { name: "Patrols 77" })).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
    fireEvent.click(button("Reject"));
    await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(0));
    expect(studio.sent()).toEqual([
      [
        "changes_reject",
        { project_id: "proj-1", proposal_id: "prop-1", reason: "Rejected by user" },
      ],
    ]);
  });

  it("can still be approved when only the preview failed", async () => {
    const answer = (name: string) => {
      if (name === "change_preview") throw { code: "INTERNAL", message: "The disk is busy" };
    };
    const studio = makeStudio({ answer });
    show(suggest({ 0: LEVEL }), studio);
    expect(await screen.findByText("Can't show this yet.")).toBeTruthy();
    expect(screen.getByText("The disk is busy.")).toBeTruthy();
    fireEvent.click(button("Approve"));
    await waitFor(() => expect(studio.sent().map(([name]) => name)).toEqual(["changes_commit"]));
  });

  it("opens each record of a suggestion for several, telling apart the same names", async () => {
    const twins = { 0: PATROLS[0], 1: PATROLS[0] } as Record<string, Fields>;
    const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
    show(suggest({ 0: LEVEL, 1: LEVEL }), makeStudio({ versions: [twins] }), { links });
    const second = await screen.findByRole("group", { name: "MARA (record 1 in Patrols)" });
    fireEvent.click(within(second).getByRole("button", { name: /^Open record/ }));
    expect(links.openEntity).toHaveBeenCalledWith({
      schemaId: "patrols",
      entityId: "1",
      label: "MARA",
    });
    cleanup();

    show(suggest({ 2: LEVEL }), makeStudio(), { links });
    await side("After");
    fireEvent.click(button("Open record"));
    expect(links.openEntity).toHaveBeenLastCalledWith({
      schemaId: "patrols",
      entityId: "2",
      label: "ODA",
    });
  });

  it("keeps an older suggestion's read-only value as it is, and says when edits leave it out", async () => {
    const stamped = { 0: { ...PATROLS[0], [STAMP]: u8(34) } } as Record<string, Fields>;
    const studio = makeStudio({ versions: [stamped] });
    show(suggest({ 0: { ...LEVEL, [STAMP]: u8(51) } }), studio);
    expect((await side("After")).getByText("Lv 20")).toBeTruthy();
    expect(screen.getByText("Also changes Rank and badge from 34 to 51.")).toBeTruthy();
    expect(rows()).toEqual(["level_0"]);
    expect(screen.getByText("2 changes, nothing saved yet")).toBeTruthy();
    expect(button("Approve").disabled).toBe(false);

    type("Level", "33");
    expect(
      screen.getByText("Rank and badge stays 34. It can't be saved with your edits."),
    ).toBeTruthy();
    expect(screen.getByText("1 change, nothing saved yet")).toBeTruthy();
    fireEvent.click(button("Approve with edits"));
    await waitFor(() => expect(studio.sent()).toHaveLength(3));
    expect(studio.sent()[0]?.[1].fields).toEqual({ level_0: u8(33) });
  });

  it("asks before it approves when the pane wants to", async () => {
    const studio = makeStudio();
    const guard = vi.fn();
    show(suggest({ 0: LEVEL }), studio, { onBeforeApprove: guard });
    await side("After");
    fireEvent.click(button("Approve"));
    expect(guard).toHaveBeenCalledTimes(1);
    expect(studio.sent()).toEqual([]);

    const proceed = guard.mock.calls[0]?.[0] as (() => void) | undefined;
    proceed?.();
    await waitFor(() => expect(studio.sent().map(([name]) => name)).toEqual(["changes_commit"]));
  });

  it("names the record of a suggestion that is no longer waiting", async () => {
    const closed = suggest(
      { 0: LEVEL },
      { status: "rejected", reject_reason: APPROVED_WITH_EDITS },
    );
    show(closed);
    expect(await screen.findByText("Suggestion for MARA approved with your edits")).toBeTruthy();
  });

  it("counts the bytes when it changes a kind of record this game doesn't list", async () => {
    show(suggest({ 0: LEVEL }), makeStudio(), { schemas: [] });
    expect(await screen.findByText("Changes 1 byte")).toBeTruthy();
    expect(screen.getByRole("article", { name: "Suggestion for patrols 0" })).toBeTruthy();
  });

  it("offers no comparison for a saved checkpoint, which makes no new version", () => {
    const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
    const patch_json = JSON.stringify({ kind: "checkpoint_pin", rev: 2, label: "Start" });
    show(suggest({}, { patch_json, status: "committed" }), makeStudio(), { links });
    expect(screen.getByText(/checkpoint "Start"/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "View changes" })).toBeNull();
  });
});
