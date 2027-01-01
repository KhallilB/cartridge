// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { type StudioClient, createPreviewStudioClient } from "../ipc/client";
import type { EntityResource, EntitySchema, ProjectSnapshot } from "../ipc/types";

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(cleanup);

type Params = Record<string, unknown>;
type Answer = (params: Params, real: () => Promise<unknown>) => unknown;

/** The whole app on a made-up game whose records link to each other. */
async function open(
  answers: Readonly<Record<string, Answer>> = {},
  change: (snapshot: ProjectSnapshot) => ProjectSnapshot = (s) => s,
  schemasOf: (schemas: readonly EntitySchema[]) => readonly EntitySchema[] = (s) => s,
  /** What is stored before the app starts. */
  before: (client: StudioClient) => Promise<unknown> = async () => {},
) {
  const preview = createPreviewStudioClient("village");
  await before(preview);
  const invokeCommand = vi.fn(async (name: string, params: Params) => {
    const real = () => preview.invokeCommand(name, params);
    const own = answers[name];
    if (own) return own(params, real);
    const raw = (await real()) as { schemas: readonly EntitySchema[] };
    if (name === "project_get") return change(raw as unknown as ProjectSnapshot);
    if (name === "entity_schemas") return { ...raw, schemas: schemasOf(raw.schemas) };
    return raw;
  });
  const client: StudioClient = { ...preview, invokeCommand };
  render(<App client={client} />);
  fireEvent.click(await screen.findByRole("button", { name: "Records" }));
  await screen.findByRole("list", { name: "Villagers" });
  const sent = (mode?: string) =>
    invokeCommand.mock.calls
      .filter(([name, p]) => name === "authoring_reconcile" && (!mode || p.mode === mode))
      .map(([, p]) => p as { request_id?: string; resources: readonly EntityResource[] });
  return { client: preview, invokeCommand, sent };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const press = (name: string | RegExp) => fireEvent.click(button(name));
const openRecord = async (name: RegExp) => {
  fireEvent.click(await screen.findByRole("button", { name }));
  await screen.findByRole("form", { name: "Villagers record" });
};
const type = (label: string, value: string) =>
  fireEvent.change(screen.getByRole("textbox", { name: label }), { target: { value } });

/** Finds and picks a linked record with the keyboard alone. */
async function pick(label: string, typed: string, name: RegExp) {
  const box = screen.getByRole("combobox", { name: label });
  act(() => box.focus());
  fireEvent.input(box, { target: { value: typed }, inputType: "insertText" });
  await screen.findByRole("option", { name });
  await waitFor(() => expect(screen.getAllByRole("option").length).toBeLessThan(12));
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect((box as HTMLInputElement).value).toMatch(name));
}
/** The chat lists it too. */
const suggestion = (words: string) =>
  within(screen.getByRole("region", { name: "Records" })).findByRole("article", {
    name: `Your suggestion: ${words}`,
  });

describe("creating a record", () => {
  it("starts from the template, is suggested, and is in the game once approved", async () => {
    const { sent } = await open();
    press("Create record");
    expect(screen.getByRole("form", { name: "New record in Villagers" })).toBeTruthy();
    expect(document.activeElement?.textContent).toBe("New record");
    const age = screen.getByRole("textbox", { name: "Age" }) as HTMLInputElement;
    expect(age.value).toBe("20");
    expect((screen.getByRole("combobox", { name: "Home" }) as HTMLInputElement).value).toBe("");
    type("Name", "Bram");
    await pick("Home", "crooked mill", /Crooked Mill/);
    press("Suggest record");

    const words = "New record in Villagers: Bram, Home Crooked Mill";
    const card = await suggestion(words);
    expect(sent().map(({ resources }) => resources)).toEqual(
      [1, 2].map(() => [
        {
          kind: "entity",
          ref: words,
          op: "create",
          schema_id: "villagers",
          fields: {
            name: { kind: "text", value: "Bram" },
            age: { kind: "u8", value: 20 },
            mood: { kind: "enum", value: "Calm" },
            home: { kind: "entity_ref", value: "places:7" },
          },
        },
      ]),
    );
    await waitFor(() => expect(document.activeElement).toBe(card));
    expect(screen.queryByRole("form", { name: "New record in Villagers" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Bram/ })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    expect(await screen.findByRole("button", { name: /^Bram/ })).toBeTruthy();
  });

  it("adds a value the template leaves out, and takes it back", async () => {
    await open();
    press("Create record");
    press("Set friends");
    expect(screen.getByRole("list", { name: "Friends" })).toBeTruthy();
    press("Cancel set friends");
    expect(screen.queryByRole("list", { name: "Friends" })).toBeNull();
  });

  it("puts each problem on its field, and clears it once that is changed", async () => {
    const { sent } = await open();
    press("Create record");
    press("Suggest record");
    const home = await screen.findByText("Home is missing. Choose a record from the list.");
    expect(home.closest(".crt-value-row")?.getAttribute("data-field")).toBe("home");
    expect(screen.getByText("Name is empty. Type a name.")).toBeTruthy();
    expect(sent("propose")).toHaveLength(0);
    type("Name", "Bram");
    expect(screen.queryByText("Name is empty. Type a name.")).toBeNull();
    expect(screen.getByText("Home is missing. Choose a record from the list.")).toBeTruthy();
  });

  it("sends one request for two presses, and the same id when tried again", async () => {
    let isBroken = true;
    const { sent } = await open({
      authoring_reconcile: (params, real) => {
        if (params.mode === "propose" && isBroken) throw { code: "INTERNAL", message: "Cut off" };
        return real();
      },
    });
    press("Create record");
    type("Name", "Bram");
    await pick("Home", "red well", /Red Well/);
    const form = screen.getByRole("form", { name: "New record in Villagers" });
    // Both before it is drawn as busy.
    act(() => {
      fireEvent.submit(form);
      fireEvent.submit(form);
    });
    // It may have got there, so it doesn't say that it didn't.
    expect(await screen.findByText("It may not have been suggested.")).toBeTruthy();
    expect(screen.queryByText(/No suggestion was made/)).toBeNull();
    expect(sent()).toHaveLength(2);
    isBroken = false;
    fireEvent.submit(form);
    await suggestion("New record in Villagers: Bram, Home Red Well");
    const [first, second, ...others] = sent("propose").map((p) => p.request_id);
    expect(second).toBe(first);
    expect(others).toEqual([]);
  });

  it("keeps what was filled in when the game has moved on", async () => {
    await open({
      authoring_reconcile: (params, real) => {
        if (params.mode === "propose") throw { code: "REVISION_CONFLICT", message: "head is 9" };
        return real();
      },
    });
    press("Create record");
    type("Name", "Bram");
    await pick("Home", "red well", /Red Well/);
    press("Suggest record");
    expect(await screen.findByText(/What you filled in is still here/)).toBeTruthy();
    expect(screen.queryByText(/head is 9/)).toBeNull();
    press("Reload");
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Bram");
  });

  it("asks before it drops what was filled in, and not when nothing was", async () => {
    await open();
    press("Create record");
    press("Cancel");
    expect(screen.queryByRole("form", { name: "New record in Villagers" })).toBeNull();
    press("Create record");
    type("Name", "Bram");
    press("Cancel");
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Bram");
    press("Cancel");
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() =>
      expect(screen.queryByRole("form", { name: "New record in Villagers" })).toBeNull(),
    );
  });

  it("keeps the form while another tool is open", async () => {
    await open();
    press("Create record");
    type("Name", "Bram");
    press("Changes");
    press("Records");
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Bram");
  });
});

describe("a form that is open while the game changes", () => {
  it("shows a warning beside its suggestion, and outlasts another version", async () => {
    const warning = {
      code: "NEARLY_FULL",
      severity: "warning",
      resource_ref: null,
      field_path: null,
      message: "Only one place is left",
      constraints: {},
      suggested_fix: null,
    };
    await open({
      authoring_reconcile: async (_, real) => ({
        ...((await real()) as object),
        diagnostics: [warning],
      }),
    });
    press("Create record");
    type("Name", "Bram");
    await pick("Home", "red well", /Red Well/);
    press("Suggest record");
    const card = await suggestion("New record in Villagers: Bram, Home Red Well");
    expect(screen.getByText("Only one place is left.")).toBeTruthy();

    press("Create record");
    type("Name", "Cobb");
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    expect(await screen.findByText("The game has a newer version now.")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Cobb");
    expect(screen.queryByText("Only one place is left.")).toBeNull();
  });
});

describe("what a game allows", () => {
  const unavailable = (snapshot: ProjectSnapshot): ProjectSnapshot => ({
    ...snapshot,
    capabilities: snapshot.capabilities.map((cap) =>
      cap.kind === "entity_create" || cap.kind === "entity_delete"
        ? { ...cap, available: false, reason: `No room to ${cap.kind.slice(7)}` }
        : cap,
    ),
  });

  it("says why, in reach of the keyboard, when it can't be done now", async () => {
    const { sent } = await open({}, unavailable);
    const create = button("Create record");
    create.focus();
    expect(document.activeElement).toBe(create);
    expect(create.getAttribute("aria-disabled")).toBe("true");
    const described = document.getElementById(create.getAttribute("aria-describedby") ?? "");
    expect(described?.textContent).toBe("No room to create");
    fireEvent.click(create);
    expect(screen.queryByRole("form", { name: "New record in Villagers" })).toBeNull();
    await openRecord(/^Odda/);
    fireEvent.click(button("Delete record"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("No room to delete")).toBeTruthy();
    expect(sent()).toEqual([]);
  });

  it.each([
    ["lists neither", ["read", "update"] as const],
    ["comes from an older runtime", undefined],
  ])("offers nothing when the kind of record %s", async (_, operations) => {
    await open({}, undefined, (schemas) =>
      schemas.map(({ operations: _old, ...schema }) => ({
        ...schema,
        ...(operations ? { operations } : {}),
      })),
    );
    expect(screen.queryByRole("button", { name: "Create record" })).toBeNull();
    await openRecord(/^Odda/);
    expect(screen.queryByRole("button", { name: "Delete record" })).toBeNull();
  });
});

describe("deleting a record", () => {
  it("asks first with the safe choice in focus, and closes the record once approved", async () => {
    const { sent } = await open();
    await openRecord(/^Pell/);
    press("Delete record");
    const dialog = await screen.findByRole("dialog", { name: "Delete Pell?" });
    const keep = within(dialog).getByRole("button", { name: "Keep record" });
    await waitFor(() => expect(document.activeElement).toBe(keep));
    fireEvent.click(keep);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(sent()).toEqual([]);

    press("Delete record");
    fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
    const words = "Delete Pell from Villagers";
    const card = await suggestion(words);
    expect(sent("propose")[0]?.resources).toEqual([
      { kind: "entity", ref: words, op: "delete", schema_id: "villagers", id: "villagers:3" },
    ]);
    expect(screen.getByRole("form", { name: "Villagers record" })).toBeTruthy();
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(screen.queryByRole("form", { name: "Villagers record" })).toBeNull(),
    );
    expect(await screen.findByRole("button", { name: /^Odda/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Pell/ })).toBeNull();
  });

  it("says why a record that is in use can't go", async () => {
    await open();
    await openRecord(/^Wenna/);
    press("Delete record");
    fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
    expect(await screen.findByText("Odda still links to it. Change Odda first.")).toBeTruthy();
  });
});

describe("changing a link", () => {
  it("suggests the whole draft at once, and saves nothing by itself", async () => {
    const { sent, invokeCommand } = await open();
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    const words = "Change Odda: Name to Oddny, Home to Tall Forge";
    const card = await suggestion(words);
    expect(sent("propose")[0]?.resources).toEqual([
      {
        kind: "entity",
        ref: words,
        op: "update",
        schema_id: "villagers",
        id: "villagers:1",
        fields: {
          name: { kind: "text", value: "Oddny" },
          home: { kind: "entity_ref", value: "places:43" },
        },
      },
    ]);
    const called = invokeCommand.mock.calls.map(([name]) => name);
    expect(called).not.toContain("entity_propose");
    expect(called).not.toContain("changes_commit");
    expect(screen.queryByRole("button", { name: "Suggest changes" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect((screen.getByRole("combobox", { name: "Home" }) as HTMLInputElement).value).toMatch(
        /^Tall Forge/,
      ),
    );
  });

  it("still saves a draft without a link change as before", async () => {
    const { sent, invokeCommand } = await open();
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    press("Save");
    await waitFor(() =>
      expect(invokeCommand.mock.calls.map(([name]) => name)).toContain("changes_commit"),
    );
    expect(sent()).toEqual([]);
  });

  it("opens the linked record by its name", async () => {
    await open();
    await openRecord(/^Odda/);
    fireEvent.click(await screen.findByRole("button", { name: "Open Old Mill" }));
    expect(await screen.findByRole("form", { name: "Places record" })).toBeTruthy();
  });

  it("keeps the draft after a conflict, and says what to do", async () => {
    await open({
      authoring_reconcile: () => {
        throw { code: "REVISION_CONFLICT", message: "head is 9" };
      },
    });
    await openRecord(/^Odda/);
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    expect(await screen.findByText(/Reload to see the latest version/)).toBeTruthy();
    const home = screen.getByRole("combobox", { name: "Home" }) as HTMLInputElement;
    expect(home.value).toMatch(/^Tall Forge/);
  });

  it("drops an answer that comes once another record is open", async () => {
    let settle = () => {};
    const { sent } = await open({
      authoring_reconcile: (_, real) =>
        new Promise((resolve) => {
          settle = () => resolve(real());
        }),
    });
    await openRecord(/^Odda/);
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    await waitFor(() => expect(sent()).toHaveLength(1));
    press(/All records/);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await openRecord(/^Pell/);
    await act(async () => settle());
    // Leaving discarded it, so the check isn't followed by a suggestion.
    expect(sent("propose")).toEqual([]);
    expect(screen.getByRole("heading", { name: "Pell" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

/** Refuses with one problem, as `authoring_reconcile` does in a dry run. */
const refuse =
  (field_path: string): Answer =>
  ({ project_id, expected_revision, mode }) => ({
    project_id,
    rev: expected_revision,
    mode,
    ok: false,
    resolved_order: ["x"],
    resolved_refs: {},
    planned_operations: [],
    patch_count: 0,
    bytes_changed: 0,
    diagnostics: [
      {
        code: "MISSING_FIELD",
        severity: "error",
        resource_ref: "x",
        field_path,
        message: "Age is missing",
        constraints: {},
        suggested_fix: "Set an age.",
      },
    ],
  });
const AGE_PROBLEM = "Age is missing. Set an age.";
const rowOf = (element: HTMLElement) =>
  element.closest(".crt-value-row")?.getAttribute("data-field");

describe("a problem on a value that isn't set", () => {
  const onlyName = (schemas: readonly EntitySchema[]) =>
    schemas.map((s) => ({
      ...s,
      creation_template: { name: { kind: "text", value: "" } } as const,
    }));

  it("shows on its row in a new record, and goes once it is set", async () => {
    await open({ authoring_reconcile: refuse("/fields/age") }, undefined, onlyName);
    press("Create record");
    press("Suggest record");
    expect(rowOf(await screen.findByText(AGE_PROBLEM))).toBe("age");
    press("Set age");
    expect(screen.queryByText(AGE_PROBLEM)).toBeNull();
  });

  it("is in the notice when the value has no row", async () => {
    await open({ authoring_reconcile: refuse("/fields/age") }, undefined, (schemas) =>
      onlyName(schemas).map((s) => ({
        ...s,
        fields: s.fields.map((f) =>
          f.name === "age"
            ? {
                ...f,
                display: {
                  short_label: null,
                  group: null,
                  member: null,
                  names: null,
                  picture: null,
                  technical: true,
                },
              }
            : f,
        ),
      })),
    );
    press("Create record");
    press("Suggest record");
    expect(rowOf(await screen.findByText(AGE_PROBLEM))).toBeUndefined();
    expect(screen.getByRole("alert").textContent).toContain(AGE_PROBLEM);
  });

  it("shows on its row in an open record", async () => {
    await open({
      authoring_reconcile: refuse("/fields/age"),
      change_preview: async (_, real) => {
        const raw = (await real()) as { records: { before: object; after: object | null }[] };
        const unset = (view: object | null) => {
          if (!view) return view;
          const { record, ...rest } = view as { record: { fields: Record<string, unknown> } };
          const { age: _age, ...fields } = record.fields;
          const age = { state: "not_stored", reason: "Nobody counted" };
          return { ...rest, record: { ...record, fields }, availability: { age } };
        };
        return {
          ...raw,
          records: raw.records.map((r) => ({
            ...r,
            before: unset(r.before),
            after: unset(r.after),
          })),
        };
      },
    });
    await openRecord(/^Odda/);
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    expect(rowOf(await screen.findByText(AGE_PROBLEM))).toBe("age");
  });
});

describe("one notice at a time", () => {
  it("says why a delete was refused after a save failed", async () => {
    await open({
      entity_propose: () => {
        throw { code: "INTERNAL", message: "Disk is full" };
      },
    });
    await openRecord(/^Wenna/);
    type("Name", "Wen");
    press("Save");
    expect(await screen.findByText(/Disk is full/)).toBeTruthy();
    press("Delete record");
    fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
    expect(await screen.findByText("Odda still links to it. Change Odda first.")).toBeTruthy();
    expect(screen.queryByText(/Disk is full/)).toBeNull();
  });
});

describe("a suggestion whose reply was lost", () => {
  it("isn't stored a second time by trying again", async () => {
    let isLost = true;
    const { client, sent } = await open({
      authoring_reconcile: async (params, real) => {
        const answer = await real();
        if (params.mode === "propose" && isLost) throw new Error("Cut off");
        return answer;
      },
    });
    press("Create record");
    type("Name", "Bram");
    await pick("Home", "red well", /Red Well/);
    press("Suggest record");
    expect(await screen.findByText("It may not have been suggested.")).toBeTruthy();
    isLost = false;
    press("Suggest record");
    await waitFor(() => expect(sent("propose")).toHaveLength(2));
    await suggestion("New record in Villagers: Bram, Home Red Well");
    const stored = await client.invokeCommand("proposal_list", {});
    expect(stored).toHaveLength(1);
  });
});

const stored = (client: StudioClient) =>
  client.invokeCommand("authoring_reconcile", {
    project_id: "preview-homebrew",
    expected_revision: 0,
    mode: "propose",
    request_id: "edit-1-1",
    resources: [
      {
        kind: "entity",
        ref: "Delete Pell from Villagers",
        op: "delete",
        schema_id: "villagers",
        id: "villagers:3",
      },
    ],
  });

describe("a record that is gone in a new version", () => {
  const approve = async () =>
    fireEvent.click(
      within(await suggestion("Delete Pell from Villagers")).getByRole("button", {
        name: "Approve",
      }),
    );

  it("closes, though it was suggested before the app started", async () => {
    await open({}, undefined, undefined, stored);
    await openRecord(/^Pell/);
    await approve();
    expect(await screen.findByRole("list", { name: "Villagers" })).toBeTruthy();
    expect(screen.queryByText(/This record can't be read/)).toBeNull();
    expect(screen.queryByRole("button", { name: /^Pell/ })).toBeNull();
  });

  it("closes when its id now stands for the next record", async () => {
    let game: StudioClient | undefined;
    const as = (raw: unknown, from: string, to: string) =>
      JSON.parse(JSON.stringify(raw).replaceAll(from, to));
    const next =
      (name: string): Answer =>
      async (params, real) => {
        if (params.rev !== 1 || !game) return real();
        const asked = as(params, "villagers:3", "villagers:2");
        return as(await game.invokeCommand(name, asked), "villagers:2", "villagers:3");
      };
    const answers = { change_preview: next("change_preview"), entity_get: next("entity_get") };
    await open(answers, undefined, undefined, async (client) => {
      game = client;
    });
    await openRecord(/^Pell/);
    press("Delete record");
    fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
    await approve();
    expect(await screen.findByRole("list", { name: "Villagers" })).toBeTruthy();
    expect(screen.queryByRole("form", { name: "Villagers record" })).toBeNull();
  });

  it("stays open with the reason when it is there but can't be read", async () => {
    const damaged: Answer = (params, real) => {
      if (params.rev === 1) throw { code: "INVALID_PARAMS", message: "Its data is damaged" };
      return real();
    };
    const answers = { change_preview: damaged, entity_get: damaged };
    await open(answers, undefined, undefined, stored);
    await openRecord(/^Odda/);
    await approve();
    expect(await screen.findByText("Its data is damaged")).toBeTruthy();
  });

  it("stays open with the reason when too many others match to tell", async () => {
    const damaged: Answer = (params, real) => {
      if (params.rev === 1) throw { code: "INVALID_PARAMS", message: "Its data is damaged" };
      return real();
    };
    const cutOff: Answer = async (params, real) => {
      const raw = (await real()) as object;
      if (params.rev !== 1 || params.query !== "villagers:1") return raw;
      const items = Array.from({ length: 100 }, (_, i) => ({
        id: `villagers:1${i + 100}`,
        label: `Villager ${i}`,
      }));
      return { ...raw, items, total: 130, truncated: true, next_offset: 100 };
    };
    const answers = { change_preview: damaged, entity_get: damaged, entity_search: cutOff };
    await open(answers, undefined, undefined, stored);
    await openRecord(/^Odda/);
    await approve();
    expect(await screen.findByText("Its data is damaged")).toBeTruthy();
  });

  it("goes back to the record it was opened from, with the changes made there", async () => {
    await open();
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    await pick("Home", "tall forge", /Tall Forge/);
    fireEvent.click(await screen.findByRole("button", { name: "Open Tall Forge" }));
    await screen.findByRole("form", { name: "Places record" });
    press("Delete record");
    fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
    const card = await suggestion("Delete Tall Forge from Places");
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    expect(await screen.findByRole("heading", { name: "Odda" })).toBeTruthy();
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Oddny");
  });
});

describe("suggesting while the result is still being worked out", () => {
  it("waits for it, as Save does", async () => {
    let settle = () => {};
    const { sent } = await open({
      change_preview: (params, real) => {
        const [edit] = params.edits as readonly { fields: object }[];
        if (!edit || Object.keys(edit.fields).length === 0) return real();
        return new Promise((resolve) => {
          settle = () => resolve(real());
        });
      },
    });
    await openRecord(/^Odda/);
    await pick("Home", "tall forge", /Tall Forge/);
    type("Name", "Oddny");
    press("Suggest changes");
    await act(() => new Promise((resolve) => setTimeout(resolve, 300)));
    expect(sent()).toEqual([]);
    await act(async () => settle());
    await suggestion("Change Odda: Name to Oddny, Home to Tall Forge");
  });
});

/** After version 1, the ids of villagers after Pell stand for the one before, as in a table. */
async function openTable(
  before: (client: StudioClient) => Promise<unknown> = async () => {},
  answers: Readonly<Record<string, Answer>> = {},
) {
  let game: StudioClient | undefined;
  const as = (raw: unknown, from: string, to: string) =>
    JSON.parse(JSON.stringify(raw).replaceAll(from, to));
  const next =
    (name: string): Answer =>
    async (params, real) => {
      const isMoved = params.rev === 1 && JSON.stringify(params).includes("villagers:3");
      if (!isMoved || !game) return real();
      const asked = as(params, "villagers:3", "villagers:2");
      return as(await game.invokeCommand(name, asked), "villagers:2", "villagers:3");
    };
  const moved = { change_preview: next("change_preview"), entity_get: next("entity_get") };
  return open({ ...moved, ...answers }, undefined, undefined, async (client) => {
    game = client;
    await before(client);
  });
}
const suggestDelete = async () => {
  press("Delete record");
  fireEvent.click(await screen.findByRole("button", { name: "Suggest delete" }));
  await suggestion("Delete Pell from Villagers");
};
/** From any card for it, as an older one is only in the chat. */
const approveDelete = async () => {
  const [card] = await screen.findAllByRole("article", {
    name: "Your suggestion: Delete Pell from Villagers",
  });
  fireEvent.click(within(card as HTMLElement).getByRole("button", { name: "Approve" }));
};

describe("what was set aside when a delete moves records", () => {
  const openHome = async () => {
    fireEvent.click(
      (
        await screen.findAllByRole("button", { name: /^Open .* (Mill|Barn|Cottage)$/ })
      )[0] as HTMLElement,
    );
    await screen.findByRole("form", { name: "Places record" });
  };

  it("never goes onto the record that has the deleted one's id now, and says so", async () => {
    await openTable();
    await openRecord(/^Pell/);
    type("Name", "Pellam");
    await suggestDelete();
    await openHome();
    await approveDelete();
    await waitFor(() => expect(screen.queryByRole("button", { name: /Back to/ })).toBeNull());
    expect(await screen.findByText("Unsaved changes to Pell were dropped")).toBeTruthy();
    expect(screen.getByRole("form", { name: "Places record" })).toBeTruthy();
  });

  it("nor onto another of that kind, whose id can have moved", async () => {
    await openTable(stored);
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    await openHome();
    await approveDelete();
    await waitFor(() => expect(screen.queryByRole("button", { name: /Back to/ })).toBeNull());
    expect(await screen.findByText("Unsaved changes to Odda were dropped")).toBeTruthy();
  });
});

describe("what was set aside when a version is saved without a suggestion", () => {
  it("is dropped after Restore, as that can bring back a deleted record", async () => {
    let restored = 0;
    const checkpoint = {
      id: "chk-1",
      project_id: "preview-homebrew",
      rev: 1,
      label: "Before Pell",
      kind: "manual",
      summary: "",
      blob_sha256: "x",
      created_at: 0,
    };
    const { invokeCommand } = await open(
      {
        checkpoint_list: ({ project_id, limit }) => ({
          ...{ project_id, items: [checkpoint], total: 1, offset: 0, limit },
          ...{ truncated: false, next_offset: null },
        }),
        checkpoint_rewind: () => {
          restored += 1;
          return { rev: restored };
        },
      },
      (s) => ({ ...s, project: { ...s.project, head_rev: restored } }),
    );
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    fireEvent.click(await screen.findByRole("button", { name: "Open Old Mill" }));
    await screen.findByRole("form", { name: "Places record" });
    press("Checkpoints");
    fireEvent.click(await screen.findByRole("button", { name: "Restore Before Pell" }));
    expect(await screen.findByText("Unsaved changes to Odda were dropped")).toBeTruthy();
    expect(invokeCommand.mock.calls.map(([name]) => name)).toContain("checkpoint_rewind");
    press("Records");
    expect(screen.getByRole("form", { name: "Places record" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Back to/ })).toBeNull();
  });
});

describe("what was set aside when your own changes are saved", () => {
  const goBack = async () => {
    fireEvent.click(await screen.findByRole("button", { name: /Back to Odda/ }));
    await screen.findByRole("heading", { name: "Odda" });
    expect((screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement).value).toBe("Oddny");
  };

  it("is kept after a save", async () => {
    const { invokeCommand } = await open();
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    fireEvent.click(await screen.findByRole("button", { name: "Open Old Mill" }));
    await screen.findByRole("form", { name: "Places record" });
    type("Beds", "7");
    press("Save");
    await screen.findByText("Saved as v1");
    expect(invokeCommand.mock.calls.map(([name]) => name)).toContain("changes_commit");
    await goBack();
  });

  it("is kept after a changed link", async () => {
    await open();
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    fireEvent.click(await screen.findByRole("button", { name: "Open Wenna" }));
    await screen.findByRole("heading", { name: "Wenna" });
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    const card = await suggestion("Change Wenna: Home to Tall Forge");
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(screen.getByText(/villagers:2 · v1/)).toBeTruthy());
    await goBack();
  });

  it("is kept after a new record of another kind", async () => {
    await open();
    const choose = async (kind: string) => {
      fireEvent.click(screen.getByRole("combobox", { name: "Kind" }));
      const option = await screen.findByRole("option", { name: kind });
      fireEvent.pointerDown(option, { pointerType: "mouse" });
      fireEvent.mouseMove(option);
      fireEvent.click(option);
      await screen.findByRole("list", { name: kind });
    };
    await choose("Places");
    press("Create record");
    type("Name", "Lone Pier");
    press("Suggest record");
    const card = await suggestion("New record in Places: Lone Pier");
    await choose("Villagers");
    await openRecord(/^Odda/);
    type("Name", "Oddny");
    fireEvent.click(await screen.findByRole("button", { name: "Open Wenna" }));
    await screen.findByRole("heading", { name: "Wenna" });
    fireEvent.click(within(card).getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(screen.getByText(/villagers:2 · v1/)).toBeTruthy());
    await goBack();
  });
});

describe("a delete that was sent, but not answered in time", () => {
  const isGone = () =>
    waitFor(() => expect(screen.queryByRole("form", { name: "Villagers record" })).toBeNull());

  it("closes the record once approved, though its reply was lost", async () => {
    await openTable(undefined, {
      authoring_reconcile: async (params, real) => {
        const answer = await real();
        if (params.mode === "propose") throw new Error("Cut off");
        return answer;
      },
    });
    await openRecord(/^Pell/);
    await suggestDelete();
    await approveDelete();
    await isGone();
  });

  it("closes it, though the record was left and opened again meanwhile", async () => {
    let settle = () => {};
    await openTable(undefined, {
      authoring_reconcile: async (params, real) => {
        const answer = await real();
        if (params.mode !== "propose") return answer;
        return new Promise((resolve) => {
          settle = () => resolve(answer);
        });
      },
    });
    await openRecord(/^Pell/);
    await suggestDelete();
    press("‹ All records");
    await openRecord(/^Pell/);
    await act(async () => settle());
    await approveDelete();
    await isGone();
  });
});

describe("two suggestions that wait", () => {
  it("closes the record when the older one deletes it", async () => {
    await openTable();
    await openRecord(/^Pell/);
    await suggestDelete();
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    await suggestion("Change Pell: Home to Tall Forge");
    await approveDelete();
    await waitFor(() =>
      expect(screen.queryByRole("form", { name: "Villagers record" })).toBeNull(),
    );
  });
});

describe("deleting while a save runs", () => {
  it("waits for it, and says why", async () => {
    let settle = () => {};
    const { invokeCommand, sent } = await open({
      changes_commit: (_, real) =>
        new Promise((resolve) => {
          settle = () => resolve(real());
        }),
    });
    await openRecord(/^Pell/);
    type("Name", "Pellam");
    press("Save");
    await waitFor(() =>
      expect(invokeCommand.mock.calls.map(([name]) => name)).toContain("changes_commit"),
    );
    const remove = button("Delete record");
    expect(remove.getAttribute("aria-disabled")).toBe("true");
    expect(
      document.getElementById(remove.getAttribute("aria-describedby") ?? "")?.textContent,
    ).toBe("Wait until your changes are saved");
    fireEvent.click(remove);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(sent()).toEqual([]);
    await act(async () => settle());
    await waitFor(() =>
      expect(button("Delete record").getAttribute("aria-disabled")).not.toBe("true"),
    );
  });
});

describe("the title of a suggestion", () => {
  it("calls a value by its name in the game", async () => {
    const display = {
      short_label: null,
      group: null,
      member: null,
      names: "ages",
      picture: null,
      technical: false,
    };
    const names = Array.from({ length: 99 }, (_, i) => ({ value: i, name: `Year ${i} of Pell` }));
    await open(
      { entity_names: ({ project_id, rev, list }) => ({ project_id, rev, list, names }) },
      undefined,
      (schemas) =>
        schemas.map((s) => ({
          ...s,
          fields: s.fields.map((f) => (f.name === "age" ? { ...f, display } : f)),
        })),
    );
    await openRecord(/^Pell/);
    await pick("Age", "year 7 of", /Year 7 of Pell/);
    await pick("Home", "tall forge", /Tall Forge/);
    press("Suggest changes");
    await suggestion("Change Pell: Age to Year 7 of Pell, Home to Tall Forge");
  });
});
