// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { APPROVED_WITH_EDITS } from "../approvals/versionActions";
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
import { stubMotion } from "../testing/fakeMotion";
import { ChatProposalCard, type ChatProposalCardProps } from "./ChatProposalCard";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

type Fields = Readonly<Record<string, FieldValue>>;
const u8 = (value: number): FieldValue => ({ kind: "u8", value });
const text = (value: string): FieldValue => ({ kind: "text", value });
const pointer = (value: number): FieldValue => ({ kind: "pointer", value });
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
    ...PATROL_SCHEMA.fields.flatMap((field) =>
      field.display?.member === 1
        ? {
            ...field,
            name: field.name.replace("1", "2"),
            label: field.label.replace("2", "3"),
            display: { ...field.display, member: 2 },
          }
        : [],
    ),
    {
      name: "camp",
      label: "Camp",
      field_type: { kind: "pointer" },
      constraints: { min: null, max: null, readonly: false },
    },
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
  const card = (p: ProposalSummary, headRev = 0) => (
    <ChatProposalCard
      client={client}
      projectId="proj-1"
      headRev={headRev}
      romSize={256}
      schemas={[SCHEMA]}
      proposals={[p]}
      proposal={p}
      {...props}
    />
  );
  const { rerender } = render(card(proposal));
  return {
    update: (next: ProposalSummary, headRev?: number) => rerender(card(next, headRev)),
  };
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

  it("calmly says no changes when what is left is what the game has", async () => {
    const same = PATROL.fields.rank as FieldValue;
    show(suggest({ 0: { ...LEVEL, rank: same } }));
    await side("After");
    fireEvent.click(button("Put level back to 12"));
    await waitFor(() => expect(screen.getByText("No changes")).toBeTruthy());
    await act(() => new Promise((done) => setTimeout(done, 200)));
    expect(document.body.textContent).not.toContain("changes nothing");
    expect(button("Approve with edits").disabled).toBe(true);
  });

  it("can't approve a suggestion that would change nothing", async () => {
    show(suggest({ 0: { rank: PATROL.fields.rank as FieldValue } }));
    expect(await screen.findByText("No changes")).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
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

  it("stays a suggestion for several when only one is left to save", async () => {
    const studio = makeStudio();
    show(suggest({ 0: LEVEL, 1: { rank: u8(1) } }), studio);
    const mara = within(await screen.findByRole("group", { name: "MARA" }));
    type("Level", "12", mara);
    fireEvent.click(button("Approve with edits"));
    await waitFor(() => expect(studio.sent()).toHaveLength(3));
    expect(studio.sent()[0]).toEqual([
      "entity_batch_propose",
      expect.objectContaining({
        edits: [{ schema_id: "patrols", entity_id: "1", fields: { rank: u8(1) } }],
      }),
    ]);
  });

  it("sends only what After showed when a smaller size removes an edited member", async () => {
    const three = { ...PATROLS[0], size: u8(3), beast_2: u8(2), level_2: u8(16) };
    const studio = makeStudio({ versions: [{ 0: three } as Record<string, Fields>] });
    show(suggest({ 0: { size: u8(2), level_1: u8(30) } }), studio);
    expect((await side("Now")).getAllByText(/^Lv /)).toHaveLength(3);
    expect((await side("After")).getByText("Lv 30")).toBeTruthy();
    type("How many", "1");
    fireEvent.click(button("Approve with edits"));
    await waitFor(() => expect(studio.sent()).toHaveLength(3));
    expect(studio.sent()[0]?.[1].fields).toEqual({ size: u8(1) });
  });

  it("says it is saving until it is saved", async () => {
    let finish = () => {};
    const answer = (name: string) =>
      name === "changes_commit"
        ? new Promise((done) => {
            finish = () => done({ rev: 1 });
          })
        : undefined;
    const proposal = suggest({ 0: LEVEL });
    const { update } = show(proposal, makeStudio({ answer }));
    await side("After");
    fireEvent.click(button("Approve"));
    expect(screen.getByText("1 change, saving")).toBeTruthy();
    // The new version can be known before the save has answered.
    update(proposal, 1);
    expect(screen.getByText("1 change, saving")).toBeTruthy();
    finish();
    expect(await screen.findByText("1 change, saved")).toBeTruthy();
  });

  it("sends nothing when the game changes while it waits to approve", async () => {
    const studio = makeStudio();
    const proposal = suggest({ 0: LEVEL });
    const { update } = show(proposal, studio);
    await side("After");
    type("Level", "33");
    fireEvent.click(button("Approve with edits"));
    expect(screen.getByText("1 change, saving")).toBeTruthy();
    update(proposal, 1);
    expect(await (await side("After")).findByText("Lv 33")).toBeTruthy();
    expect(
      await screen.findByText(
        /^It was made for the original game, but the game is now v1. Ask the agent for a new one/,
      ),
    ).toBeTruthy();
    expect(button("Approve with edits").disabled).toBe(true);
    expect(studio.sent()).toEqual([]);
  });

  it("never says it is saving a suggestion that has just expired, and keeps focus", async () => {
    const studio = makeStudio();
    const expiry = Math.floor(Date.now() / 1000) + 60;
    show(suggest({ 0: LEVEL }, { expires_at: expiry }), studio);
    await side("After");
    const seen: string[] = [];
    const record = (changes: MutationRecord[]) =>
      seen.push(...changes.map(({ oldValue }) => oldValue ?? ""));
    const observer = new MutationObserver(record);
    observer.observe(document.body, {
      subtree: true,
      characterData: true,
      characterDataOldValue: true,
    });
    vi.spyOn(Date, "now").mockReturnValue((expiry + 1) * 1000);
    button("Approve").focus();
    fireEvent.click(button("Approve"));
    record(observer.takeRecords());
    observer.disconnect();

    expect(seen).toContain("Suggested");
    expect(seen).not.toContain("Saving");
    expect(screen.getByText("Expired")).toBeTruthy();
    expect(screen.getAllByText(/It has expired/)).toHaveLength(1);
    expect(document.activeElement).toBe(screen.getByRole("article"));
    expect(studio.sent()).toEqual([]);
  });

  it("says it has expired by itself, and stops taking edits", async () => {
    show(suggest({ 0: LEVEL }, { expires_at: Math.floor(Date.now() / 1000) + 2 }));
    await side("After");
    expect(screen.getByText("Suggested")).toBeTruthy();
    const words = "It has expired. Ask the agent for a new one.";
    expect(await screen.findByText(words, {}, { timeout: 4000 })).toBeTruthy();
    expect(screen.getByText("Expired")).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
    expect(row("level_0").dataset.locked).toBe("true");
  });

  it("shows what was saved, not edits left on it, once its plain copy is approved", async () => {
    const stamped = { 0: { ...PATROLS[0], [STAMP]: u8(34) } } as Record<string, Fields>;
    const suggestion = suggest({ 0: { ...LEVEL, [STAMP]: u8(51) } });
    const { update } = show(suggestion, makeStudio({ versions: [stamped] }));
    await side("After");
    type("Level", "33");
    expect(await (await side("After")).findByText("Lv 33")).toBeTruthy();

    update({ ...suggestion, status: "committed" }, 1);
    expect(screen.getByText("Approved")).toBeTruthy();
    expect(await (await side("After")).findByText("Lv 20")).toBeTruthy();
    expect(row("level_0").textContent).toBe("Level20was 12");
    expect(screen.getByText("Also changed Rank and badge from 34 to 51.")).toBeTruthy();
    expect(screen.getByText("2 changes, saved")).toBeTruthy();
  });

  it("approves once however often Approve is pressed", async () => {
    const studio = makeStudio();
    let proceed = () => {};
    show(suggest({ 0: LEVEL }), studio, {
      onBeforeCommit: (run) => {
        proceed = run;
      },
    });
    await side("After");
    fireEvent.click(button("Approve"));
    act(() => proceed());
    act(() => proceed());
    expect(button("Approve").disabled).toBe(true);
    fireEvent.click(button("Approve"));
    await screen.findByText("1 change, saved");
    // A second yes can come while the question fades out, after it was saved.
    act(() => proceed());
    await act(() => new Promise((done) => setTimeout(done, 50)));
    expect(screen.getByText("1 change, saved")).toBeTruthy();
    expect(studio.sent().map(([name]) => name)).toEqual(["changes_commit"]);
  });

  it("keeps half-typed text when its record is folded away", async () => {
    const camps = Object.fromEntries(
      Object.entries(PATROLS).map(([id, fields]) => [id, { ...fields, camp: pointer(8) }]),
    );
    const edits = Object.fromEntries(NAMES.map((_, i) => [i, { camp: pointer(16) }]));
    show(suggest(edits), makeStudio({ versions: [camps] }));
    fireEvent.click(await screen.findByRole("button", { name: "Show 2 more records" }));
    const pell = () => within(screen.getByRole("group", { name: "PELL" }));
    type("Camp", "0xZZ", pell());
    expect(button("Approve").disabled).toBe(true);

    fireEvent.click(button("Show fewer records"));
    expect(screen.getByText(/^PELL: Camp: /)).toBeTruthy();
    fireEvent.click(button("Show 2 more records"));
    const camp = pell().getByRole<HTMLInputElement>("textbox", { name: "Camp" });
    expect(camp.value).toBe("0xZZ");
    fireEvent.change(camp, { target: { value: "0x00000010" } });
    expect(button("Approve").disabled).toBe(false);
  });

  it("keeps keyboard focus on itself once its buttons are gone", async () => {
    const proposal = suggest({ 0: LEVEL });
    const studio = makeStudio();
    const { update } = show(proposal, studio);
    await side("After");
    button("Approve").focus();
    fireEvent.click(button("Approve"));
    await screen.findByText("1 change, saved");
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("article")));

    // Approved with edits or rejected, it becomes one line.
    update({ ...proposal, status: "rejected" });
    const line = await screen.findByText(/^Suggestion for .* rejected$/);
    expect(document.activeElement).toBe(line);
  });

  it("says Replaced by a newer suggestion, with no buttons", async () => {
    const proposal = suggest({ 0: LEVEL });
    const newer = suggest({ 0: { level_0: u8(30) } }, { id: "prop-2", request_id: "req-2" });
    const studio = makeStudio();
    const { update } = show(proposal, studio, { proposals: [proposal, newer] });
    await side("After");
    button("Reject").focus();
    update({ ...proposal, status: "rejected", reject_reason: "replaced_by:prop-2" });
    const line = await screen.findByText("Replaced by a newer suggestion");
    expect(document.querySelector(".crt-chat-suggestion")?.textContent).toBe(line.textContent);
    expect(screen.queryAllByRole("button")).toEqual([]);
    expect(document.activeElement).toBe(line);
  });

  it("says a person's own save was replaced, as the activity list does", async () => {
    const newer = suggest({ 0: LEVEL }, { id: "prop-2", request_id: "req-2" });
    const own = suggest(
      { 0: LEVEL },
      {
        request_id: "edit-1766480000000-1",
        status: "rejected",
        reject_reason: "replaced_by:prop-2",
      },
    );
    show(own, makeStudio(), { proposals: [own, newer] });
    expect(await screen.findByText("Replaced by a newer suggestion")).toBeTruthy();
  });

  it("does not take a person's own reason for a replacement", async () => {
    const newer = suggest({ 0: LEVEL }, { id: "prop-2", request_id: "req-2" });
    for (const reject_reason of [
      "replaced_by:prop-3",
      "replaced_by:",
      "replaced_by:prop-1",
      "It was replaced_by:prop-2",
    ]) {
      const proposal = suggest({ 0: LEVEL }, { status: "rejected", reject_reason });
      show(proposal, makeStudio(), { proposals: [proposal, newer] });
      expect(await screen.findByText("Suggestion for MARA rejected")).toBeTruthy();
      expect(screen.queryByText(/Replaced/)).toBeNull();
      cleanup();
    }
  });

  it("leaves focus alone when it is decided somewhere else", async () => {
    const proposal = suggest({ 0: LEVEL });
    const { update } = show(proposal);
    await side("After");
    update({ ...proposal, status: "rejected" });
    await screen.findByText("Suggestion for MARA rejected");
    expect(document.activeElement).toBe(document.body);
  });

  it("folds more than three records and says how many", async () => {
    show(suggest(Object.fromEntries(NAMES.map((_, i) => [i, LEVEL]))));
    const groups = () => screen.getAllByRole("region", { name: "Result" }).length;
    await screen.findByRole("group", { name: "MARA" });
    expect(groups()).toBe(3);
    expect(screen.getByText("5 changes, nothing saved yet")).toBeTruthy();
    expect(button("Show 2 more records").getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(button("Show 2 more records"));
    expect(groups()).toBe(5);
    expect(button("Show fewer records").getAttribute("aria-expanded")).toBe("true");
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
    // The game may hold something else by now.
    expect((await side("Before")).getByText("Lv 12")).toBeTruthy();
    expect(
      screen.getByText(/^It was made for the original game, but the game is now v2/),
    ).toBeTruthy();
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
    expect(await within(row("level_0")).findByText(/Must be 1 to 100/)).toBeTruthy();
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

  it("calls a read-only value what the record calls it", async () => {
    const stamped = { 0: { ...PATROLS[0], [STAMP]: u8(1) } } as Record<string, Fields>;
    const studio = makeStudio({ versions: [stamped] });
    const client: StudioClient = {
      ...studio.client,
      invokeCommand: async (name, params) => {
        const reply = await studio.client.invokeCommand(name, params);
        if (name !== "change_preview") return reply;
        const { records, ...rest } = reply as { records: { before: object }[] };
        const named = (view: object) => ({ ...view, names: { [STAMP]: "Lost seal" } });
        return { ...rest, records: records.map((r) => ({ ...r, before: named(r.before) })) };
      },
    };
    const display = SCHEMA.fields.find((f) => f.name === "rank")?.display;
    const fields = SCHEMA.fields.map((f) => (f.name === STAMP ? { ...f, display } : f));
    const schemas = [{ ...SCHEMA, fields }];
    show(suggest({ 0: { ...LEVEL, [STAMP]: u8(2) } }), { client }, { schemas });
    const words = "Also changes Rank and badge from Lost seal to Captain.";
    expect(await screen.findByText(words)).toBeTruthy();
  });

  it("asks before it approves when the pane wants to", async () => {
    const studio = makeStudio();
    const guard = vi.fn();
    show(suggest({ 0: LEVEL }), studio, { onBeforeCommit: guard });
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

  it("shows all of a long sentence once it is no longer waiting", () => {
    const what_changes = "You start with 5 lives, ".repeat(8).trim();
    const parts = [{ name: "Lives", number: true, can_be_negative: false }];
    const patch_json = JSON.stringify({
      kind: "byte_patches",
      patches: PATCHES,
      what_changes,
      parts,
    });
    show(suggest({}, { patch_json, status: "rejected" }));
    const line = screen.getByText(what_changes).closest("p");
    expect(line?.className).toBe("crt-chat-aside");
    expect(line?.title).toBe("");
  });

  it("shows the bytes when it changes a kind of record this game doesn't list", async () => {
    const answer = (name: string, { rev, offset, len }: Record<string, unknown>) =>
      name === "rom_read_region" ? { rev, offset, len, bytes: [9] } : undefined;
    const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
    show(suggest({ 0: LEVEL }), makeStudio({ answer }), { schemas: [], links });
    const at = within(await screen.findByRole("group", { name: /^Starts 16 bytes/ }));
    expect(await screen.findByText("Changes 1 byte in 1 place")).toBeTruthy();
    expect(at.getByRole("figure", { name: "Now" }).textContent).toBe("Now09");
    expect(at.getByRole("figure", { name: "After" }).textContent).toBe("After03");
    expect(screen.getByRole("article", { name: "Suggestion for patrols 0" })).toBeTruthy();
    fireEvent.click(button("View bytes"));
    expect(links.openBytes).toHaveBeenCalledWith(16);
  });

  it("offers no comparison for a saved checkpoint, which makes no new version", () => {
    const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
    const patch_json = JSON.stringify({ kind: "checkpoint_pin", rev: 2, label: "Start" });
    show(suggest({}, { patch_json, status: "committed" }), makeStudio(), { links });
    expect(screen.getByRole("heading", { name: "A checkpoint" })).toBeTruthy();
    // An agent's name for it can't turn the words around it.
    expect(screen.getByText("Start").tagName).toBe("BDI");
    expect(screen.getByRole("article").textContent).toContain('v2 as the checkpoint "Start"');
    expect(screen.queryByRole("button", { name: "View changes" })).toBeNull();
  });

  it("wraps active suggestions in ReviewCard with save drift separate from loadedRev freshness", async () => {
    const proposal = suggest({ 0: LEVEL }, { expected_revision: 2 });
    const studio = makeStudio({ versions: [PATROLS, PATROLS, PATROLS, PATROLS] });
    const { rerender } = render(
      <ChatProposalCard
        client={studio.client}
        projectId="proj-1"
        headRev={2}
        loadedRev={1}
        romSize={256}
        schemas={[SCHEMA]}
        proposals={[proposal]}
        proposal={proposal}
      />,
    );
    await side("After");
    const review = document.querySelector<HTMLElement>(".kb-chat-review");
    expect(review?.dataset.drift).toBe("current");
    expect(review?.dataset.freshness).toBe("stale");
    expect(screen.getByText("Emulator")).toBeTruthy();
    expect(review?.textContent).toContain("Stale, passed on 1");
    expect(button("Approve").disabled).toBe(false);

    rerender(
      <ChatProposalCard
        client={studio.client}
        projectId="proj-1"
        headRev={3}
        loadedRev={3}
        romSize={256}
        schemas={[SCHEMA]}
        proposals={[proposal]}
        proposal={proposal}
      />,
    );
    expect(review?.dataset.drift).toBe("drifted");
    expect(review?.dataset.freshness).toBe("fresh");
    expect(review?.textContent).toContain("Passed on 3");
    expect(button("Approve").disabled).toBe(true);

    rerender(
      <ChatProposalCard
        client={studio.client}
        projectId="proj-1"
        headRev={2}
        loadedRev={null}
        romSize={256}
        schemas={[SCHEMA]}
        proposals={[proposal]}
        proposal={proposal}
      />,
    );
    expect(review?.dataset.drift).toBe("current");
    expect(review?.dataset.freshness).toBe("unknown");
    expect(review?.textContent).toContain("Not known");

    rerender(
      <ChatProposalCard
        client={studio.client}
        projectId="proj-1"
        headRev={4}
        loadedRev={4}
        romSize={256}
        schemas={[SCHEMA]}
        proposals={[{ ...proposal, status: "committed" }]}
        proposal={{ ...proposal, status: "committed" }}
      />,
    );
    expect(review?.dataset.receipt).toBe("applied");
    expect(review?.textContent).toContain("Applied as version 3.");
  });

  describe("while it moves", () => {
    let motion: ReturnType<typeof stubMotion>;
    beforeEach(() => {
      motion = stubMotion();
    });
    afterEach(() => {
      motion.restore();
      vi.unstubAllGlobals();
    });
    const card = () => document.querySelector<HTMLElement>("article");
    const finish = () =>
      act(async () => {
        for (const one of motion.running()) one.finish();
      });

    it("lifts a rejected card away, which nobody can press or hear, and moves focus on", async () => {
      const proposal = suggest({ 0: LEVEL });
      const { update } = show(proposal);
      await side("After");
      fireEvent.click(button("Reject"));
      await waitFor(() => expect(button("Reject").disabled).toBe(false));
      update({ ...proposal, status: "rejected" });
      act(motion.layout);

      const leaving = () => document.querySelector<HTMLElement>(".kb-chat-review");
      expect(leaving()?.inert).toBe(true);
      expect(screen.queryByRole("button", { name: "Approve" })).toBeNull();
      expect(document.activeElement?.textContent).toMatch(/^Suggestion/);
      expect(motion.running(leaving()).map(({ frames }) => frames.at(-1))).toEqual([
        { translate: "0px -24px" },
        { opacity: 0 },
      ]);
      await finish();
      expect(leaving()).toBeNull();
      expect(card()).toBeNull();
    });

    it("turns milky only when it goes out of date in front of the person", async () => {
      const { update } = show(suggest({ 0: LEVEL }));
      await side("After");
      expect(card()?.dataset.justOutdated).toBeUndefined();
      update(suggest({ 0: LEVEL }), 1);
      expect(card()?.dataset.justOutdated).toBe("true");
      cleanup();

      show(suggest({ 0: LEVEL }), makeStudio(), { headRev: 1 });
      expect(await screen.findByText("Out of date")).toBeTruthy();
      expect(card()?.dataset.justOutdated).toBeUndefined();
    });

    it("moves nothing when it couldn't be saved", async () => {
      const answer = (name: string) => {
        if (name === "changes_commit") throw { code: "INTERNAL", message: "The disk is full" };
      };
      show(suggest({ 0: LEVEL }), makeStudio({ answer }));
      await side("After");
      fireEvent.click(button("Approve"));
      expect(await screen.findByText(/The disk is full/)).toBeTruthy();
      expect(motion.running()).toEqual([]);
      expect(card()?.dataset.justSaved).toBeUndefined();
      expect(row("level_0").dataset.state).toBe("proposed");
    });

    it("saves the latest value when it is approved while After is still moving", async () => {
      const onCommitted = vi.fn();
      const studio = makeStudio();
      show(suggest({ 0: LEVEL }), studio, { onCommitted });
      await side("After");
      type("Level", "33");
      await waitFor(() => expect(motion.running().length).toBeGreaterThan(0));
      fireEvent.click(button("Approve with edits"));
      await waitFor(() => expect(onCommitted).toHaveBeenCalledWith(1));
      expect(studio.sent()[0]?.[1].fields).toEqual({ level_0: u8(33) });
      await finish();
      expect((await side("After")).getByText("Lv 33")).toBeTruthy();
      expect((await side("After")).queryByText("Lv 20")).toBeNull();
      expect(card()?.dataset.justSaved).toBe("true");
    });
  });
});
