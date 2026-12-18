// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { CapabilityDescriptor, EntitySchema } from "../ipc/types";
import { SchemaInspector } from "./SchemaInspector";
import type { EntityRecord } from "./model";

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
  label: "ROM Sections",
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

function makeClient(invokeCommand = vi.fn()): StudioClient {
  return {
    mode: "tauri",
    listCommands: vi.fn().mockResolvedValue([]),
    invokeCommand,
    subscribeStudioEvents: vi.fn(() => () => {}),
  };
}

describe("SchemaInspector", () => {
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

  it("updates local draft at 0 ms with zero IPC calls while typing, then batches only modified fields on Save", async () => {
    const invoke = vi.fn().mockImplementation(async (name: string) => {
      if (name === "changes_propose") return { id: "prop-42" };
      if (name === "changes_commit") return { rev: 3 };
      return null;
    });
    const client = makeClient(invoke);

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
    expect(invoke).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledTimes(2);
    });

    expect(invoke).toHaveBeenNthCalledWith(
      1,
      "changes_propose",
      expect.objectContaining({
        project_id: "p1",
        expected_revision: 2,
        schema_id: "trainers",
        entity_id: "trainer-1",
        ops: [
          { field: "party_0_lvl", value: { kind: "u8", value: 16 } },
          { field: "title", value: { kind: "text", value: "CHAMP" } },
        ],
      }),
    );
    expect(invoke).toHaveBeenNthCalledWith(2, "changes_commit", {
      project_id: "p1",
      proposal_id: "prop-42",
    });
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
      message: "Expected rev 2, head is now 3",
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
      expect(screen.getByRole("alert").textContent).toContain("Expected rev 2, head is now 3");
    });

    // User input is preserved after conflict.
    expect(nameInput.value).toBe("KEPT");

    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(onReload).toHaveBeenCalledTimes(1);
  });

  it("renders non-colour-only Layer 1 read-only banner with exact capability reason and seals controls", () => {
    const { container } = render(
      <SchemaInspector
        projectId="p1"
        rev={0}
        schema={TRAINER_LIKE_SCHEMA}
        record={TRAINER_LIKE_RECORD}
        capabilities={LAYER1_CAPS}
      />,
    );

    const banner = screen.getByRole("status");
    expect(banner.textContent).toContain("Read-only");
    expect(banner.textContent).toContain("Unverified ROM: Layer 1 read-only mode");

    expect(container.querySelector("[data-cast-state]")?.getAttribute("data-cast-state")).toBe(
      "sealed",
    );
    expect((screen.getByLabelText("Lead Level") as HTMLInputElement).readOnly).toBe(true);
    expect((screen.getByLabelText("Display Name") as HTMLInputElement).readOnly).toBe(true);
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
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

    expect(screen.getByText(/at most 10 characters/i)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    expect(invoke).not.toHaveBeenCalled();
  });
});
