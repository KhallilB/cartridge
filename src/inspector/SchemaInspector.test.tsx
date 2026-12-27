// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { type StudioClient, createPreviewStudioClient } from "../ipc/client";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import { stubMotion } from "../testing/fakeMotion";
import { SchemaInspector } from "./SchemaInspector";
import type { EntityRecord, FieldValue } from "./model";

afterEach(() => {
  cleanup();
});

const EDITABLE_CAPS: readonly CapabilityDescriptor[] = [
  { kind: "entity_read", available: true, reason: null },
  { kind: "entity_edit", available: true, reason: null },
];

const LAYER1_CAPS: readonly CapabilityDescriptor[] = [
  { kind: "entity_read", available: true, reason: null },
  { kind: "entity_edit", available: false, reason: "Unverified ROM: Layer 1 read-only mode" },
];

const TRAINER_LIKE_SCHEMA: EntitySchema = {
  id: "trainers",
  label: "Trainers",
  fields: [
    {
      name: "party_0_lvl",
      label: "Lead Level",
      field_type: { kind: "u8" },
      constraints: { min: 1, max: 100, readonly: false },
    },
    {
      name: "party_0_species",
      label: "Lead Species",
      field_type: { kind: "u16" },
      constraints: { min: 1, max: 500, readonly: false },
    },
    {
      name: "title",
      label: "Display Name",
      field_type: { kind: "text", max_len: 10 },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "ai_style",
      label: "AI Style",
      field_type: { kind: "enum", variants: ["basic", "tactical", "boss"] },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "double_battle",
      label: "Double Battle",
      field_type: { kind: "bool" },
      constraints: { min: null, max: null, readonly: false },
    },
  ],
};

const TRAINER_LIKE_RECORD: EntityRecord = {
  schema_id: "trainers",
  id: "trainer-1",
  fields: {
    party_0_lvl: { kind: "u8", value: 15 },
    party_0_species: { kind: "u16", value: 25 },
    title: { kind: "text", value: "RIVAL" },
    ai_style: { kind: "enum", value: "basic" },
    double_battle: { kind: "bool", value: false },
  },
};

const HOMEBREW_SCHEMA: EntitySchema = {
  id: "rom_sections",
  label: "Game sections",
  fields: [
    {
      name: "offset",
      label: "Section Offset",
      field_type: { kind: "u32" },
      constraints: { min: 0, max: 1048576, readonly: false },
    },
    {
      name: "entry_ptr",
      label: "Entry Pointer",
      field_type: { kind: "pointer" },
      constraints: { min: null, max: null, readonly: false },
    },
    {
      name: "magic",
      label: "Magic Bytes",
      field_type: { kind: "bytes", len: 2 },
      constraints: { min: null, max: null, readonly: false },
    },
  ],
};

const HOMEBREW_RECORD: EntityRecord = {
  schema_id: "rom_sections",
  id: "sec-0",
  fields: {
    offset: { kind: "u32", value: 256 },
    entry_ptr: { kind: "pointer", value: 0x080000c0 },
    magic: { kind: "bytes", value: [0xde, 0xad] },
  },
};

const SPELL_SCHEMA: EntitySchema = {
  id: "enemies",
  label: "Enemies",
  fields: [
    {
      name: "spell",
      label: "Spell",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 255, readonly: false },
      display: {
        short_label: null,
        group: null,
        member: null,
        names: "spells",
        picture: null,
        technical: false,
      },
    },
    {
      name: "level",
      label: "Level",
      field_type: { kind: "u8" },
      constraints: { min: 1, max: 100, readonly: false },
    },
  ],
};
const SPELL_RECORD: EntityRecord = {
  schema_id: "enemies",
  id: "0",
  fields: { spell: { kind: "u8", value: 1 }, level: { kind: "u8", value: 8 } },
};
const SPELL_NAMES = new Map([
  [
    "spells",
    Array.from({ length: 20 }, (_, value) => ({
      value,
      name: `Spell ${String.fromCharCode(65 + value)}`,
    })),
  ],
]);

/** A browser submits the form on Enter unless the key press is cancelled. */
function pressEnter(input: HTMLInputElement) {
  if (fireEvent.keyDown(input, { key: "Enter" }) && input.form) fireEvent.submit(input.form);
}

function makeClient(invokeCommand = vi.fn()): StudioClient {
  return {
    mode: "tauri",
    listCommands: vi.fn().mockResolvedValue([]),
    invokeCommand,
    subscribeStudioEvents: vi.fn(() => () => {}),
  };
}

/** Saves everything; its previews can't be read, so After is never shown. */
const savesAs = (id: string) =>
  vi.fn(async (name: string) => {
    if (name === "entity_propose") return { id };
    return name === "changes_commit" ? { rev: 3 } : {};
  });

describe("SchemaInspector", () => {
  it("says who else changes with a record before anything is edited", () => {
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={SPELL_SCHEMA}
        record={SPELL_RECORD}
        shared={{ text: "2 other wardens change too", records: [] }}
        capabilities={EDITABLE_CAPS}
      />,
    );
    expect(screen.getAllByText("2 other wardens change too")).toHaveLength(1);
  });

  it("renders both trainer-style and generic homebrew schemas purely from EntitySchema", () => {
    const { rerender } = render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
      />,
    );

    expect(screen.getByLabelText("Lead Level")).toBeTruthy();
    expect(screen.getByLabelText("Lead Species")).toBeTruthy();
    expect(screen.getByLabelText("Display Name")).toBeTruthy();
    expect(screen.getByLabelText("AI Style")).toBeTruthy();
    expect(screen.getByLabelText("Double Battle")).toBeTruthy();

    rerender(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        capabilities={EDITABLE_CAPS}
      />,
    );

    expect((screen.getByLabelText("Section Offset") as HTMLInputElement).value).toBe("256");
    expect((screen.getByLabelText("Entry Pointer") as HTMLInputElement).value).toBe("0x080000C0");
    expect((screen.getByLabelText("Magic Bytes") as HTMLInputElement).value).toBe("DE AD");
  });

  it("updates values at once without staging anything, then saves only the changed ones together", async () => {
    const invoke = vi.fn().mockImplementation(async (name: string) => {
      if (name === "entity_propose") return { id: "prop-42" };
      if (name === "changes_commit") return { rev: 3 };
      return null;
    });
    const client = makeClient(invoke);
    const saving = () => invoke.mock.calls.filter(([name]) => name !== "change_preview");

    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={client}
      />,
    );

    const levelInput = screen.getByLabelText("Lead Level") as HTMLInputElement;
    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;

    fireEvent.keyDown(levelInput, { key: "ArrowUp" });
    fireEvent.change(nameInput, { target: { value: "CHAMP" } });

    expect(levelInput.value).toBe("16");
    expect(nameInput.value).toBe("CHAMP");
    expect(saving()).toEqual([]);

    const save = screen.getByRole("button", { name: "Save" });
    save.focus();
    expect(await screen.findByText("Save changes")).toBeTruthy();
    fireEvent.click(save);

    await waitFor(() => expect(saving()).toHaveLength(2));

    expect(invoke).toHaveBeenCalledWith(
      "entity_propose",
      expect.objectContaining({
        project_id: "p1",
        // Marks it as the player's own, so it never shows as the agent's suggestion.
        request_id: expect.stringMatching(/^edit-\d+-\d+$/),
        expected_revision: 2,
        schema_id: "trainers",
        entity_id: "trainer-1",
        fields: {
          party_0_lvl: { kind: "u8", value: 16 },
          title: { kind: "text", value: "CHAMP" },
        },
      }),
    );
    expect(saving()[1]).toEqual([
      "changes_commit",
      {
        project_id: "p1",
        proposal_id: "prop-42",
      },
    ]);
  });

  it("reverts local draft on Discard without invoking IPC", () => {
    const invoke = vi.fn();
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );

    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "EDITED" } });
    expect(nameInput.value).toBe("EDITED");

    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(nameInput.value).toBe("RIVAL");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("surfaces REVISION_CONFLICT while preserving user input and offering Reload", async () => {
    const invoke = vi.fn().mockRejectedValue({
      code: "REVISION_CONFLICT",
      message:
        "Expected version 2, but the current version is 3. Read the project again, then retry.",
    });
    const onReload = vi.fn();

    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
        onReload={onReload}
      />,
    );

    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "KEPT" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain(
        "Reload to see the latest version, then make your change again.",
      );
    });
    expect(screen.getByRole("alert").textContent).not.toContain("Read the project");

    // User input is preserved after conflict.
    expect(nameInput.value).toBe("KEPT");

    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(onReload).toHaveBeenCalledTimes(1);
  });

  it("renders non-colour-only Layer 1 read-only banner with exact capability reason and seals controls", () => {
    render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={LAYER1_CAPS}
      />,
    );

    const banner = screen.getByRole("status");
    expect(banner.textContent).toContain("Can't be changed");
    expect(banner.textContent).toContain("Unverified ROM: Layer 1 read-only mode");

    expect((screen.getByLabelText("Lead Level") as HTMLInputElement).readOnly).toBe(true);
    expect((screen.getByLabelText("Display Name") as HTMLInputElement).readOnly).toBe(true);
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
  });

  it("blocks Save and displays inline validation error when a field violates schema bounds", () => {
    const invoke = vi.fn();
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );

    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "WAYTOOLONGNAME" } });

    expect(screen.getByText(/^Can have at most 10 characters$/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    expect(invoke).not.toHaveBeenCalled();
  });

  it("locks inputs through commit and async onCommitted refresh so edits cannot be lost across reload", async () => {
    let resolvePropose!: (v: unknown) => void;
    let resolveCommitted!: () => void;
    const invoke = vi.fn().mockImplementation((name: string) => {
      if (name === "entity_propose") {
        return new Promise((res) => {
          resolvePropose = res;
        });
      }
      if (name === "changes_commit") return Promise.resolve({ rev: 3 });
      return Promise.resolve(null);
    });
    const onCommitted = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveCommitted = res;
        }),
    );

    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
        onCommitted={onCommitted}
      />,
    );

    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "FIRST" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    // Inputs are locked while Save is in flight.
    expect(nameInput.readOnly).toBe(true);
    fireEvent.change(nameInput, { target: { value: "SECOND" } });
    expect(nameInput.value).toBe("FIRST");

    await waitFor(() => expect(invoke).toHaveBeenCalledWith("entity_propose", expect.anything()));
    resolvePropose({ id: "prop-99" });

    // Inputs stay locked while async onCommitted (store.reconnect) is still pending.
    await waitFor(() => {
      expect(onCommitted).toHaveBeenCalledWith(3);
    });
    expect(nameInput.readOnly).toBe(true);

    resolveCommitted();
    await waitFor(() => {
      expect(nameInput.readOnly).toBe(false);
    });
    expect(nameInput.value).toBe("FIRST");
  });

  it("shows the change going in only when this edit was saved, not when another version drops it", async () => {
    const motion = stubMotion();
    const title = { text: "RIVAL", field: null };
    const at = (rev: number, level: number) => (
      <SchemaInspector
        projectId="p1"
        rev={rev}
        schema={TRAINER_LIKE_SCHEMA}
        record={{
          ...TRAINER_LIKE_RECORD,
          fields: { ...TRAINER_LIKE_RECORD.fields, party_0_lvl: { kind: "u8", value: level } },
        }}
        outcome={{ main: { picture: null, title, details: [] }, members: [] }}
        capabilities={EDITABLE_CAPS}
        client={client}
      />
    );
    const client = makeClient(savesAs("prop-1"));
    const raise = async () => {
      fireEvent.keyDown(screen.getByLabelText("Lead Level"), { key: "ArrowUp" });
      const after = await screen.findByRole("figure", { name: "After" });
      for (const one of motion.running()) one.finish();
      return after;
    };
    const { rerender } = render(at(2, 15));
    const dropped = await raise();
    rerender(at(3, 15));
    expect(motion.running(dropped).map(({ delay }) => delay)).toEqual([0]);

    const saved = await raise();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(client.invokeCommand).toHaveBeenCalledWith("changes_commit", expect.anything()),
    );
    rerender(at(4, 16));
    expect(motion.running(saved)[0]?.delay).toBeGreaterThan(0);

    // A later edit that is dropped isn't taken for the saved one.
    const later = await raise();
    fireEvent.click(await screen.findByRole("button", { name: "Discard" }));
    expect(motion.running(later).map(({ delay }) => delay)).toEqual([0]);
    motion.restore();
    vi.unstubAllGlobals();
  });

  it("treats invalid raw pointer text as unsaved and resets raw input buffer on Discard", () => {
    const onUnsavedChange = vi.fn();
    render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(vi.fn())}
        onUnsavedChange={onUnsavedChange}
      />,
    );

    const ptrInput = screen.getByLabelText("Entry Pointer") as HTMLInputElement;
    expect(ptrInput.value).toBe("0x080000C0");
    expect(screen.queryByRole("button", { name: "Discard" })).toBeNull();

    fireEvent.change(ptrInput, { target: { value: "not-hex" } });
    expect(ptrInput.value).toBe("not-hex");
    expect(screen.getByText(/Not a hex number/i)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    expect(onUnsavedChange).toHaveBeenLastCalledWith("draft", true);

    const discardBtn = screen.getByRole("button", { name: "Discard" });
    discardBtn.focus();
    fireEvent.click(discardBtn);
    expect((screen.getByLabelText("Entry Pointer") as HTMLInputElement).value).toBe("0x080000C0");
    expect(screen.queryByText(/Not a hex number/i)).toBeNull();
    expect(onUnsavedChange).toHaveBeenLastCalledWith("draft", false);
    expect(screen.queryByRole("button", { name: "Discard" })).toBeNull();
    // The pressed button is gone, so focus stays in the footer instead of leaving the panel.
    expect(document.activeElement).toBe(screen.getByText("No changes"));
  });

  it("drops the text error when the old value is put back", () => {
    render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(vi.fn())}
      />,
    );
    const pointer = screen.getByLabelText<HTMLInputElement>("Entry Pointer");
    fireEvent.change(pointer, { target: { value: "0x20" } });
    fireEvent.change(pointer, { target: { value: "zz" } });
    fireEvent.click(screen.getByRole("button", { name: "Put entry pointer back to 0x080000C0" }));
    expect(pointer.value).toBe("0x080000C0");
    expect(screen.queryByText(/Not a hex number/i)).toBeNull();
    expect(screen.getByText("No changes")).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Section Offset"), { target: { value: "512" } });
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Save" }).disabled).toBe(false);
  });

  it("never saves on Enter while a searchable list is open", async () => {
    const invoke = vi.fn().mockResolvedValue({});
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={SPELL_SCHEMA}
        record={SPELL_RECORD}
        names={SPELL_NAMES}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );
    fireEvent.change(screen.getByLabelText("Level"), { target: { value: "9" } });
    const spell = screen.getByRole<HTMLInputElement>("combobox", { name: "Spell" });
    spell.focus();
    const type = (value: string) =>
      fireEvent.input(spell, { target: { value }, inputType: "insertText" });

    // Several matches: Enter picks none of them.
    type("spell");
    expect((await screen.findAllByRole("option")).length).toBe(20);
    pressEnter(spell);
    expect(spell.value).toBe("spell");
    expect(screen.getByText("1 change, not saved")).toBeTruthy();

    type("zzz");
    await waitFor(() => expect(screen.queryAllByRole("option")).toHaveLength(0));
    pressEnter(spell);
    expect(spell.value).toBe("zzz");

    type("ll t");
    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
    pressEnter(spell);
    await waitFor(() => expect(spell.getAttribute("aria-expanded")).toBe("false"));
    expect(spell.value).toBe("Spell T");
    expect(screen.getByText("2 changes, not saved")).toBeTruthy();
    expect(invoke).not.toHaveBeenCalledWith("entity_propose", expect.anything());
  });

  it("shows the record's value after a reset, not the last choice", async () => {
    const at = (rev: number) => (
      <SchemaInspector
        projectId="p1"
        rev={rev}
        schema={SPELL_SCHEMA}
        record={SPELL_RECORD}
        names={SPELL_NAMES}
        capabilities={EDITABLE_CAPS}
        client={makeClient(vi.fn())}
      />
    );
    const { rerender } = render(at(2));
    const spell = screen.getByRole<HTMLInputElement>("combobox", { name: "Spell" });
    spell.focus();
    fireEvent.input(spell, { target: { value: "ll t" }, inputType: "insertText" });
    fireEvent.click(await screen.findByRole("option"));
    expect(spell.value).toBe("Spell T");

    rerender(at(3));
    expect(document.activeElement).toBe(spell);
    expect(spell.value).toBe("Spell B");
  });

  it("says it is updating when the first change takes long to work out", async () => {
    const outcome = {
      main: { picture: null, title: { text: "Moss Guard", field: null }, details: [] },
      members: [],
    };
    render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        outcome={outcome}
        capabilities={EDITABLE_CAPS}
        client={makeClient(vi.fn(() => new Promise(() => {})))}
      />,
    );
    const [box] = screen.getAllByRole<HTMLInputElement>("textbox");
    const caption = () => document.querySelector("figcaption")?.textContent;
    expect(caption()).toBe("Select anything to change it");
    fireEvent.change(box as HTMLInputElement, { target: { value: "2" } });
    fireEvent.blur(box as HTMLInputElement);
    expect(caption()).toBe("Select anything to change it");
    await waitFor(() => expect(caption()).toBe("Now, updating…"), { timeout: 3000 });
  });

  it("says a read-only record is updating too", () => {
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        refreshing
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={LAYER1_CAPS}
      />,
    );
    expect(screen.getByText("Updating…")).toBeTruthy();
  });

  it("resets raw pointer input buffer when revision changes", () => {
    const client = makeClient(vi.fn());
    const { rerender } = render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        capabilities={EDITABLE_CAPS}
        client={client}
      />,
    );

    const ptrInput = screen.getByLabelText("Entry Pointer") as HTMLInputElement;
    fireEvent.change(ptrInput, { target: { value: "not-hex" } });
    expect(ptrInput.value).toBe("not-hex");

    rerender(
      <SchemaInspector
        projectId="p1"
        rev={1}
        schema={HOMEBREW_SCHEMA}
        record={HOMEBREW_RECORD}
        capabilities={EDITABLE_CAPS}
        client={client}
      />,
    );

    expect((screen.getByLabelText("Entry Pointer") as HTMLInputElement).value).toBe("0x080000C0");
    expect(screen.queryByText(/Not a hex number/i)).toBeNull();
  });

  it("reports a staged edit without an id instead of committing a guessed one", async () => {
    const invoke = vi.fn().mockResolvedValue({});
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );
    fireEvent.change(screen.getByLabelText("Display Name"), { target: { value: "MIRA" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    const failure = await screen.findByRole("alert");
    expect(failure.textContent).toContain("Not saved");
    // The footer stays in view wherever the values are scrolled to.
    const save = screen.getByRole("button", { name: "Save" });
    expect(failure.closest(".crt-inspector-foot")?.contains(save)).toBe(true);
    expect(failure.compareDocumentPosition(save)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    expect(invoke.mock.calls.map(([name]) => name)).not.toContain("changes_commit");
  });

  it("renders and validates only fields present on sparse entity records so Save stays enabled", async () => {
    const invoke = savesAs("prop-sparse");
    const sparseRecord: EntityRecord = {
      schema_id: "trainers",
      id: "trainer-sparse",
      fields: {
        title: { kind: "text", value: "MIRA" },
        party_0_lvl: { kind: "u8", value: 12 },
      },
    };
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={sparseRecord}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );

    // Absent schema fields (Lead Species, AI Style, Double Battle) are not rendered or required.
    expect(screen.queryByLabelText("Lead Species")).toBeNull();
    expect(screen.queryByLabelText("AI Style")).toBeNull();
    expect(screen.queryByLabelText("Double Battle")).toBeNull();

    const nameInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: "RIVAL" } });

    const saveBtn = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
    expect(saveBtn.disabled).toBe(false);
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith(
        "entity_propose",
        expect.objectContaining({
          schema_id: "trainers",
          entity_id: "trainer-sparse",
          fields: { title: { kind: "text", value: "RIVAL" } },
        }),
      );
    });
  });

  it("initializes and refreshes the Inspector only with records from the matching revision", async () => {
    const form = () => screen.getByRole("form", { name: / record$/ });
    let headRev = 2;
    let resolveGet: (v: unknown) => void = () => {};
    const invoke = vi.fn().mockImplementation((name: string) => {
      if (name === "project_get") {
        return Promise.resolve({
          project: {
            id: "p1",
            title: "Demo",
            base_blob_sha256: "0",
            head_rev: headRev,
            created_at: 0,
          },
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
          capabilities: EDITABLE_CAPS,
        });
      }
      if (name === "entity_schemas") {
        return Promise.resolve({
          project_id: "p1",
          rev: headRev,
          profile_id: "demo",
          schemas: [TRAINER_LIKE_SCHEMA],
        });
      }
      if (name === "proposal_list") return Promise.resolve([]);
      if (name === "entity_search") {
        return Promise.resolve({
          project_id: "p1",
          rev: 2,
          schema_id: "trainers",
          items: [{ id: "trainer-1", label: "Rival" }],
          total: 1,
          offset: 0,
          limit: 50,
          truncated: false,
          next_offset: null,
        });
      }
      if (name === "entity_propose") return Promise.resolve({ id: "prop-refresh" });
      if (name === "changes_commit") {
        headRev = 3;
        return Promise.resolve({ rev: headRev });
      }
      if (name === "entity_get") {
        return new Promise((res) => {
          resolveGet = res;
        });
      }
      return Promise.resolve({});
    });

    render(<App client={makeClient(invoke)} initialProjectId="p1" />);
    await screen.findByRole("heading", { name: "Demo · v2" });

    fireEvent.click(screen.getByRole("button", { name: /Find record/i }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /Rival/i })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("button", { name: /Rival/i }));

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("entity_get", expect.objectContaining({ rev: 2 })),
    );
    // Before entity_get resolves, inspector form must NOT mount with empty defaults.
    expect(screen.queryByLabelText("Display Name")).toBeNull();

    resolveGet({ project_id: "p1", rev: 2, record: TRAINER_LIKE_RECORD });
    await waitFor(() => {
      expect((screen.getByLabelText("Display Name") as HTMLInputElement).value).toBe("RIVAL");
    });
    fireEvent.change(screen.getByLabelText("Display Name"), { target: { value: "CHAMP" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("entity_get", expect.objectContaining({ rev: 3 }));
    });

    const refreshingInput = screen.getByLabelText("Display Name") as HTMLInputElement;
    expect(refreshingInput.value).toBe("CHAMP");
    expect(refreshingInput.readOnly).toBe(true);
    expect(form().textContent).toContain("v2");

    resolveGet({
      project_id: "p1",
      rev: 3,
      record: {
        ...TRAINER_LIKE_RECORD,
        fields: {
          ...TRAINER_LIKE_RECORD.fields,
          title: { kind: "text", value: "CHAMP" },
          party_0_lvl: { kind: "u8", value: 17 },
        },
      },
    });
    await waitFor(() => {
      expect((screen.getByLabelText("Lead Level") as HTMLInputElement).value).toBe("17");
      expect((screen.getByLabelText("Display Name") as HTMLInputElement).value).toBe("CHAMP");
      expect((screen.getByLabelText("Display Name") as HTMLInputElement).readOnly).toBe(false);
      expect(form().textContent).toContain("v3");
    });
    expect(screen.getByText("No changes")).toBeTruthy();
  });

  it("lets other values save when one already breaks its limit", async () => {
    const invoke = savesAs("prop-limit");
    const record: EntityRecord = {
      ...TRAINER_LIKE_RECORD,
      fields: { ...TRAINER_LIKE_RECORD.fields, party_0_lvl: { kind: "u8", value: 0 } },
    };
    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={record}
        limits={{ party_0_species: { min: 1, max: 30, reason: "Only 30 are known" } }}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
      />,
    );
    const level = screen.getByLabelText<HTMLInputElement>("Lead Level");
    level.focus();
    fireEvent.blur(level);
    expect(level.value).toBe("0");

    // The record's own limit counts, not the schema's 500.
    const species = screen.getByLabelText<HTMLInputElement>("Lead Species");
    const save = () => screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
    fireEvent.change(species, { target: { value: "31" } });
    expect(save().disabled).toBe(true);
    const error = screen.getByText("Must be 1 to 30. Only 30 are known");
    expect(species.getAttribute("aria-describedby")).toContain(error.id);

    fireEvent.change(species, { target: { value: "26" } });
    fireEvent.click(save());
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "entity_propose",
        expect.objectContaining({ fields: { party_0_species: { kind: "u16", value: 26 } } }),
      ),
    );
  });

  it("names values and applies the record's limits once it is open", async () => {
    render(<App client={createPreviewStudioClient()} />);
    fireEvent.click(await screen.findByRole("button", { name: /Find record/i }));
    fireEvent.click(await screen.findByRole("button", { name: /Game title/ }));

    // The chat's suggestion has a value called Kind as well.
    const record = within(await screen.findByRole("form", { name: "Game sections record" }));
    expect((await record.findByRole("combobox", { name: "Kind" })).textContent).toBe("Text");
    expect(record.getByRole("group", { name: "Copies 1 of 1, can't add more yet" })).toBeTruthy();
  });

  describe("preview", () => {
    const PACK_SCHEMA: EntitySchema = {
      id: "packs",
      label: "Packs",
      fields: [
        {
          name: "size",
          label: "Size",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 6, readonly: false },
        },
        {
          name: "level_1",
          label: "Second level",
          field_type: { kind: "u8" },
          constraints: { min: 1, max: 100, readonly: false },
          display: {
            short_label: null,
            group: null,
            member: 1,
            names: null,
            picture: null,
            technical: false,
          },
        },
      ],
    };
    const PACK: EntityRecord = {
      schema_id: "packs",
      id: "0",
      fields: { size: { kind: "u8", value: 2 }, level_1: { kind: "u8", value: 6 } },
    };
    const outcomeOf = ({ fields }: EntityRecord) => ({
      main: {
        picture: null,
        title: { text: `PACK OF ${fields.size?.value}`, field: "size" },
        details: [],
      },
      members: [],
    });

    /** Refuses what the runtime refuses: a level over 100, and any edit to a member that is gone. */
    function openPack(first: "works" | "fails" = "works") {
      let previewing = first;
      const invoke = vi.fn(async (name: string, params: Record<string, unknown>) => {
        if (name === "entity_propose") return { id: "prop-1" };
        if (name === "changes_commit") return { rev: 3 };
        if (previewing === "fails") throw { code: "IO", message: "The game file can't be read" };
        const [{ fields }] = params.edits as [{ fields: EntityRecord["fields"] }];
        const after = { ...PACK, fields: { ...PACK.fields, ...fields } };
        const small = Number(after.fields.size?.value) < 2;
        let error = null;
        if (small && fields.level_1) error = "Second level: the pack has only 1";
        else if (Number(after.fields.level_1?.value) === 66) error = "Second level: 66 is taken";
        if (small) after.fields = { size: after.fields.size as FieldValue };
        const view = (record: EntityRecord) => ({
          record,
          names: {},
          limits: {},
          outcome: outcomeOf(record),
        });
        const ids = { schema_id: "packs", entity_id: "0" };
        return {
          project_id: "p1",
          rev: 2,
          records: [
            { ...ids, before: view(PACK), after: error ? null : view(after), notes: [], error },
          ],
        };
      });
      const client = makeClient(invoke as StudioClient["invokeCommand"] & typeof invoke);
      const pack = (refreshing = false) => (
        <SchemaInspector
          projectId="p1"
          rev={2}
          refreshing={refreshing}
          schema={PACK_SCHEMA}
          record={PACK}
          outcome={outcomeOf(PACK)}
          capabilities={EDITABLE_CAPS}
          client={client}
        />
      );
      const { rerender } = render(pack());
      const box = (name: string) => screen.queryByRole<HTMLInputElement>("textbox", { name });
      return {
        box,
        refresh: () => rerender(pack(true)),
        failFromNow: () => {
          previewing = "fails";
        },
        asked: () => invoke.mock.calls.map(([name]) => name),
        type: (name: string, value: string) =>
          fireEvent.change(box(name) as HTMLInputElement, { target: { value } }),
        save: () => screen.getByRole<HTMLButtonElement>("button", { name: "Save" }),
        savedFields: async () => {
          await waitFor(() =>
            expect(invoke.mock.calls.map(([name]) => name)).toContain("changes_commit"),
          );
          return invoke.mock.calls.find(([name]) => name === "entity_propose")?.[1].fields;
        },
      };
    }

    it("says Can't show this yet when previewing fails, and still saves", async () => {
      const pack = openPack("fails");
      pack.type("Size", "1");
      expect(await screen.findByText("Can't show this yet")).toBeTruthy();
      expect(screen.getByText("The game file can't be read")).toBeTruthy();
      expect(pack.save().disabled).toBe(false);
      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ size: { kind: "u8", value: 1 } });
    });

    it("drops a removed member's edit when the party shrinks", async () => {
      const pack = openPack();
      pack.type("Second level", "50");
      pack.type("Size", "1");
      expect(await screen.findByText("PACK OF 1")).toBeTruthy();
      expect(pack.box("Second level")).toBeNull();
      expect(screen.getByText("1 change, not saved")).toBeTruthy();

      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ size: { kind: "u8", value: 1 } });
      // The result stays put until the new version is read.
      expect(screen.getByText("PACK OF 1")).toBeTruthy();
    });

    it("drops it even when Save is pressed before After has caught up", async () => {
      const pack = openPack();
      pack.type("Second level", "50");
      pack.type("Size", "1");
      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ size: { kind: "u8", value: 1 } });
    });

    it("never says No changes while the party grows back", async () => {
      const pack = openPack();
      pack.type("Second level", "50");
      pack.type("Size", "1");
      expect(await screen.findByText("PACK OF 1")).toBeTruthy();
      pack.type("Size", "2");
      expect(screen.queryByText("No changes")).toBeNull();
      expect(screen.getByText("1 change, not saved")).toBeTruthy();

      // Save waits for After, so the edit that came back is sent too.
      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ level_1: { kind: "u8", value: 50 } });
      expect(pack.box("Second level")?.value).toBe("50");
    });

    it("keeps a removed member's edit when previewing then fails", async () => {
      const pack = openPack();
      pack.type("Second level", "50");
      pack.type("Size", "1");
      expect(await screen.findByText("PACK OF 1")).toBeTruthy();
      pack.failFromNow();
      pack.type("Size", "2");
      expect(await screen.findByText("Can't show this yet")).toBeTruthy();
      expect(pack.box("Second level")?.value).toBe("50");
      expect(screen.getByText("1 change, not saved")).toBeTruthy();
      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ level_1: { kind: "u8", value: 50 } });
    });

    it("waits for After before it saves", async () => {
      const pack = openPack();
      pack.type("Size", "3");
      fireEvent.click(pack.save());
      expect(pack.box("Size")?.readOnly).toBe(true);
      expect(await pack.savedFields()).toEqual({ size: { kind: "u8", value: 3 } });
      expect(pack.asked()).toEqual(["change_preview", "entity_propose", "changes_commit"]);
    });

    it("saves nothing when the After it waited for is refused", async () => {
      const pack = openPack();
      pack.type("Second level", "66");
      fireEvent.click(pack.save());
      expect(await screen.findByText("66 is taken")).toBeTruthy();
      await waitFor(() => expect(pack.box("Second level")?.readOnly).toBe(false));
      expect(pack.asked()).not.toContain("entity_propose");
      expect(screen.getByText("1 change, not saved")).toBeTruthy();
    });

    it("waits for a new answer after a failure too", async () => {
      const pack = openPack("fails");
      pack.type("Second level", "50");
      expect(await screen.findByText("Can't show this yet")).toBeTruthy();
      pack.type("Second level", "51");
      fireEvent.click(pack.save());
      expect(await pack.savedFields()).toEqual({ level_1: { kind: "u8", value: 51 } });
      expect(pack.asked().filter((name) => name === "change_preview")).toHaveLength(2);
    });

    it("keeps its caption while the record refreshes", () => {
      const pack = openPack();
      pack.refresh();
      expect(screen.getByText("Select anything to change it")).toBeTruthy();
    });

    it("keeps Save off while the runtime refuses a value", async () => {
      const pack = openPack();
      pack.type("Second level", "66");
      expect(await screen.findByText("66 is taken")).toBeTruthy();
      expect(pack.save().disabled).toBe(true);
      pack.type("Second level", "65");
      await waitFor(() => expect(pack.save().disabled).toBe(false));
      expect(screen.queryByText("66 is taken")).toBeNull();
    });
  });

  it("emits a transient Toast on save instead of an inline alert", async () => {
    const invoke = savesAs("prop-toast");
    const onNotify = vi.fn();

    render(
      <SchemaInspector
        projectId="p1"
        rev={2}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={EDITABLE_CAPS}
        client={makeClient(invoke)}
        onNotify={onNotify}
      />,
    );

    fireEvent.change(screen.getByLabelText("Display Name"), { target: { value: "BLUE" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => {
      expect(onNotify).toHaveBeenCalledWith({
        title: "Saved as v3",
        description: "1 change to Trainers.",
        type: "success",
      });
    });
    expect(screen.queryByText("Saved as v3")).toBeNull();
  });

  it("scrolls the record the agent is on inside its own pane, not the drawer around it", () => {
    const scrollIntoView = vi.fn();
    const inspector = (seq: number) => (
      <div style={{ overflowY: "auto" }} data-testid="pane">
        <SchemaInspector
          projectId="proj-1"
          rev={1}
          schema={TRAINER_LIKE_SCHEMA}
          record={TRAINER_LIKE_RECORD}
          capabilities={EDITABLE_CAPS}
          followAgent
          agentFocus={{
            schemaId: "trainers",
            entityId: "trainer-1",
            summary: "",
            square: null,
            seq,
            timestampMs: 1,
          }}
        />
      </div>
    );
    const { rerender } = render(inspector(0));
    const pane = screen.getByTestId("pane");
    Object.defineProperty(pane, "scrollHeight", { value: 1000 });
    Object.defineProperty(pane, "clientHeight", { value: 400 });
    pane.getBoundingClientRect = () => new DOMRect(0, 100, 300, 400);
    const form = screen.getByRole("form");
    form.scrollIntoView = scrollIntoView;
    form.getBoundingClientRect = () => new DOMRect(0, 128, 300, 900);
    rerender(inspector(1));
    expect(pane.scrollTop).toBe(28);
    expect(scrollIntoView).not.toHaveBeenCalled();
  });

  it("keeps CanBeStored and NotStored fields visible even when absent from record.fields", () => {
    const schemaWithUnavailable: EntitySchema = {
      ...TRAINER_LIKE_SCHEMA,
      fields: [
        ...TRAINER_LIKE_SCHEMA.fields,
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
          name: "unstored_stat",
          label: "Unstored stat",
          field_type: { kind: "u8" },
          constraints: { min: 0, max: 255, readonly: true },
          display: {
            short_label: "Unstored stat",
            group: "Loadout",
            member: null,
            names: null,
            picture: null,
            technical: false,
          },
        },
      ],
    };
    render(
      <SchemaInspector
        projectId="proj-1"
        rev={1}
        schema={schemaWithUnavailable}
        record={TRAINER_LIKE_RECORD}
        availability={{
          gear: { state: "can_be_stored", reason: "No room in this layout yet." },
          unstored_stat: { state: "not_stored", reason: "Cannot be stored in this format." },
        }}
        capabilities={EDITABLE_CAPS}
      />,
    );
    expect(screen.getByText("No room in this layout yet.")).toBeTruthy();
    expect(screen.getByText("Cannot be stored in this format.")).toBeTruthy();
    expect(document.querySelector('[data-field="gear"]')?.getAttribute("data-state")).not.toBe(
      "proposed",
    );
  });
});
