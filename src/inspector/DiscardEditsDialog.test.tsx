// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { PREVIEW_PROJECT_ID, type StudioClient, createPreviewStudioClient } from "../ipc/client";
import type { ProjectSnapshot, ProposalSummary } from "../ipc/types";
import { DiscardEditsDialog } from "./DiscardEditsDialog";

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(cleanup);

const offset = () => screen.findByLabelText<HTMLInputElement>(/^Offset/);
const prompt = () =>
  screen.queryByRole("dialog", { name: /^(Discard unsaved edits|Save a new version)\?$/ });

async function pick(name: RegExp) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const palette = await screen.findByRole("dialog", { name: "Find a record" });
  fireEvent.click(await within(palette).findByRole("button", { name }));
}

async function editTitleBlock() {
  await pick(/Game title/);
  const field = await offset();
  field.focus();
  fireEvent.change(field, { target: { value: "200" } });
  await screen.findByText("1 change, not saved");
}

const DISCARD = ["Discard unsaved edits?", "Discard edits"] as const;
const SAVE = ["Save a new version?", "Save anyway"] as const;

it.each([
  [
    { record: true, suggestions: [], leaving: false },
    DISCARD,
    "Your changes to this record haven't been saved, and this loses them.",
  ],
  [
    { record: true, suggestions: ["MARA"], leaving: false },
    DISCARD,
    "Your changes to this record haven't been saved, and this loses them. It also makes your edits on the suggestion for MARA out of date.",
  ],
  [
    { record: false, suggestions: ["MARA", "3 records"], leaving: false },
    SAVE,
    "This makes your edits on 2 suggestions out of date.",
  ],
  [
    { record: false, suggestions: [], leaving: false, gone: ["Member 2 Level"] },
    DISCARD,
    "This removes Member 2 Level, so your unsaved change to it on the map will be lost.",
  ],
  [
    { record: false, suggestions: [], leaving: false, moved: "MARA" },
    SAVE,
    "This can put someone or something else in MARA's place on the map, so your unsaved changes to MARA may be lost.",
  ],
  [
    { record: false, suggestions: ["OREN"], leaving: false, moved: "MARA" },
    SAVE,
    "This can put someone or something else in MARA's place on the map, so your unsaved changes to MARA may be lost. It also makes your edits on the suggestion for OREN out of date.",
  ],
  [
    { record: true, suggestions: [], leaving: false, moved: "MARA" },
    DISCARD,
    "Your changes to this record haven't been saved, and this loses them. This can put someone or something else in MARA's place on the map, so your unsaved changes to MARA may be lost.",
  ],
  [
    { record: true, suggestions: ["MARA"], leaving: false, gone: ["Level", "Sight", "Badge"] },
    DISCARD,
    "Your changes to this record haven't been saved, and this loses them. This removes Level, Sight and Badge, so your unsaved changes to them on the map will be lost. It also makes your edits on the suggestion for MARA out of date.",
  ],
  [
    { record: true, suggestions: [], leaving: true },
    DISCARD,
    "Your changes to this record haven't been saved. Leaving now loses them.",
  ],
  [
    { record: false, suggestions: ["MARA"], leaving: true },
    DISCARD,
    "Your edits on the suggestion for MARA haven't been saved. Leaving now loses them.",
  ],
  [
    { record: true, suggestions: ["MARA"], leaving: true },
    DISCARD,
    "Your changes to this record and your edits on the suggestion for MARA haven't been saved. Leaving now loses them.",
  ],
  [
    { record: false, map: true, suggestions: ["MARA"], leaving: true },
    DISCARD,
    "Your changes on the map and your edits on the suggestion for MARA haven't been saved. Leaving now loses them.",
  ],
  [
    { record: false, map: true, typed: true, suggestions: [], leaving: true },
    DISCARD,
    "What you were typing isn't a value yet, and going to another map loses it.",
  ],
  [
    { record: true, map: true, saving: true, suggestions: [], leaving: true },
    DISCARD,
    "Your changes to this record haven't been saved. Leaving now loses them. Your changes on the map are still being saved. If that fails, leaving now loses them.",
  ],
])("says what %j loses", (lost, [title, button], words) => {
  const focus = { current: null };
  render(
    <DiscardEditsDialog
      open
      lost={lost}
      onKeep={() => {}}
      onDiscard={() => {}}
      discardFocusRef={focus}
    />,
  );
  const dialog = within(screen.getByRole("dialog", { name: title }));
  expect(dialog.getByText(words)).toBeTruthy();
  expect(dialog.getByRole("button", { name: button })).toBeTruthy();
});

it.each([false, true])(
  "gives the focus a place on Keep, with its button gone: %s",
  async (gone) => {
    const place = { current: null as HTMLButtonElement | null };
    let openedBy: Event | undefined;
    const show = (open: boolean, hasButton: boolean) => (
      <>
        <button
          type="button"
          ref={(button) => {
            place.current = button;
          }}
        >
          Place
        </button>
        {hasButton && (
          <button
            type="button"
            onClick={(e) => {
              openedBy = e.nativeEvent;
            }}
          >
            Asks
          </button>
        )}
        <DiscardEditsDialog
          open={open}
          lost={{ record: false, suggestions: ["MARA"], leaving: false }}
          onKeep={() => rerender(show(false, !gone))}
          onDiscard={() => {}}
          discardFocusRef={{ current: null }}
          saveFocusRef={place}
          openedBy={openedBy}
        />
      </>
    );
    const { rerender } = render(show(false, true));
    const asks = screen.getByRole("button", { name: "Asks" });
    asks.focus();
    fireEvent.click(asks);
    rerender(show(true, true));
    const keep = await screen.findByRole("button", { name: "Keep editing" });
    rerender(show(true, !gone));
    fireEvent.click(keep);
    await waitFor(() => expect(document.activeElement).toBe(gone ? place.current : asks));
  },
);

describe("leaving unsaved inspector edits", () => {
  it("asks before another entity replaces them, and keeps them unless told otherwise", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(prompt()).toBeNull());
    const field = await offset();
    expect(field.value).toBe("200");
    await waitFor(() => expect(document.activeElement).toBe(field));
    expect(screen.getByRole("heading", { name: "Game title" })).toBeTruthy();

    await pick(/Header Entry Point/);
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
    expect(prompt()).toBeNull();
    expect(screen.queryByText("1 change, not saved")).toBeNull();
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Records" })),
    );
  });

  it("does not ask when nothing would be lost", async () => {
    render(<App client={createPreviewStudioClient()} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    await pick(/Game title/);
    expect(prompt()).toBeNull();
    expect((await offset()).value).toBe("200");

    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    await pick(/Header Entry Point/);
    expect(prompt()).toBeNull();
    expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
  });

  it("asks before another project replaces them", async () => {
    const preview = createPreviewStudioClient();
    const opened = vi.fn();
    const snapshot = async (id: unknown) => {
      const base = (await preview.invokeCommand("project_get", {})) as { project: object };
      return { ...base, project: { ...base.project, id } };
    };
    const client: StudioClient = {
      ...preview,
      mode: "tauri",
      invokeCommand: async (name, params) => {
        if (name === "project_list" || name === "rom_library_list")
          return { items: [], next_offset: null };
        if (name === "rom_probe") {
          return {
            header: {
              platform_id: "gba",
              title: "HB",
              game_code: "HB00",
              maker_code: "00",
              version: 0,
              header_checksum_valid: true,
              rom_size: 256,
              sha256: "00".repeat(32),
            },
            layer: 1,
            profile_id: null,
            profile_title: null,
            downgrade_reason: "no profile",
            capabilities: [],
          };
        }
        if (name === "project_import") return snapshot("p-2");
        if (name === "workspace_state_sync") return { ok: true };
        if (name === "project_get" && params.project_id === "p-2") {
          opened();
          return snapshot("p-2");
        }
        return preview.invokeCommand(name, params);
      },
    };
    const start = (await preview.invokeCommand("project_get", {})) as { project: { id: string } };
    render(
      <App client={client} initialProjectId={start.project.id} pickRom={async () => "/b.gba"} />,
    );
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();

    fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
    fireEvent.click(await screen.findByRole("button", { name: "+ New Project" }));
    fireEvent.click(await screen.findByRole("button", { name: "Choose .gba file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create project" }));
    const discard = await screen.findByRole("button", { name: "Discard edits" });
    expect(opened).not.toHaveBeenCalled();
    fireEvent.click(discard);
    await waitFor(() => expect(opened).toHaveBeenCalled());
  });

  const pending = (id: string, patch: object): ProposalSummary => ({
    id,
    project_id: PREVIEW_PROJECT_ID,
    request_id: `req-${id}`,
    expected_revision: 1,
    patch_json: JSON.stringify(patch),
    status: "pending",
    reject_reason: null,
    expires_at: Math.floor(Date.now() / 1000) + 300,
    created_at: Math.floor(Date.now() / 1000),
  });

  it("asks before a record opened from its saved edit in Changes replaces them", async () => {
    const preview = createPreviewStudioClient();
    const edit = pending("p-saved", {
      kind: "byte_patches",
      schema_id: "rom_sections",
      entity_id: "hdr-entry",
      fields: { offset: { kind: "u32", value: 4 } },
      patches: [{ offset: 0, bytes: [4] }],
    });
    const entry = (rev: number) => ({
      schema_id: "rom_sections",
      id: "hdr-entry",
      fields: { offset: { kind: "u32", value: rev === 0 ? 0 : 4 } },
    });
    const client: StudioClient = {
      ...preview,
      invokeCommand: async (name, params) => {
        if (name === "project_get") {
          const base = (await preview.invokeCommand(name, params)) as ProjectSnapshot;
          const capabilities = base.capabilities.map((c) =>
            c.kind === "byte_diff" ? { ...c, available: true } : c,
          );
          return { ...base, capabilities, project: { ...base.project, head_rev: 1 } };
        }
        if (name === "entity_get") {
          const base = (await preview.invokeCommand(name, { ...params, rev: 0 })) as object;
          return { ...base, rev: 1 };
        }
        if (name === "proposal_list") return [{ ...edit, status: "committed" }];
        if (name === "entity_get_batch") {
          const rev = Number(params.rev);
          return { project_id: params.project_id, rev, records: [entry(rev)] };
        }
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();
    fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    const changes = screen.getByLabelText("Changes panel");
    fireEvent.click(await within(changes).findByRole("button", { name: /^Open .*hdr-entry/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    expect(await screen.findByRole("heading", { name: "Header Entry Point" })).toBeTruthy();
  });

  it.each([
    {
      action: "approving a suggestion for the open entity",
      proposal: pending("p-entity", {
        kind: "byte_patches",
        schema_id: "rom_sections",
        entity_id: "hdr-title",
        fields: { size: { kind: "u32", value: 12 } },
        patches: [{ offset: 160, bytes: [192, 0, 0, 0] }],
      }),
      place: "Records panel",
      button: "Approve",
    },
    {
      action: "approving a project-wide suggestion",
      proposal: pending("p-project", { kind: "revert_to_revision", target_revision: 0 }),
      place: "Agent chat",
      button: "Approve",
    },
    {
      action: "restoring an older version",
      proposal: null,
      place: "Changes panel",
      button: "Restore Original",
    },
  ])("asks before $action replaces them", async ({ proposal, place, button }) => {
    const preview = createPreviewStudioClient();
    const committed = vi.fn();
    const client: StudioClient = {
      ...preview,
      invokeCommand: async (name, params) => {
        if (name === "project_get") {
          const base = (await preview.invokeCommand(name, params)) as { project: object };
          return { ...base, project: { ...base.project, head_rev: 1 } };
        }
        if (name === "entity_get") {
          const base = (await preview.invokeCommand(name, { ...params, rev: 0 })) as object;
          return { ...base, rev: 1 };
        }
        if (name === "proposal_list") return proposal ? [proposal] : [];
        if (name === "changes_revert_propose") return { id: "p-undo" };
        if (name === "changes_commit") {
          committed(params.proposal_id);
          return { rev: 2 };
        }
        return preview.invokeCommand(name, params);
      },
    };
    render(<App client={client} />);
    await screen.findByRole("main", { name: "Agent chat" });
    await editTitleBlock();
    if (place === "Changes panel") fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    const panel = screen.getByLabelText(place);

    const proceed = await within(panel).findByRole<HTMLButtonElement>("button", { name: button });
    await waitFor(() => expect(proceed.disabled).toBe(false));
    fireEvent.click(proceed);
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    await waitFor(() => expect(prompt()).toBeNull());
    expect(committed).not.toHaveBeenCalled();
    expect(screen.getByLabelText<HTMLInputElement>(/^Offset/).value).toBe("200");

    fireEvent.click(within(panel).getByRole("button", { name: button }));
    fireEvent.click(await screen.findByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(committed).toHaveBeenCalledTimes(1));
  });

  describe("with edits on a suggestion", () => {
    const suggestion = (id: string, entity_id: string, offset: number) =>
      pending(id, {
        kind: "byte_patches",
        schema_id: "rom_sections",
        entity_id,
        fields: { offset: { kind: "u32", value: offset } },
        patches: [{ offset: 160, bytes: [offset] }],
      });

    const TWO = [suggestion("p-title", "hdr-title", 14), suggestion("p-entry", "hdr-entry", 6)];

    async function open(suggestions: readonly ProposalSummary[] = TWO, commitMs = 0) {
      let head = 1;
      let saved = "";
      const preview = createPreviewStudioClient();
      const committed = vi.fn();
      const client: StudioClient = {
        ...preview,
        invokeCommand: async (name, params) => {
          if (name === "project_get") {
            const base = (await preview.invokeCommand(name, params)) as { project: object };
            return { ...base, project: { ...base.project, head_rev: head } };
          }
          if (name === "entity_get" || name === "entity_get_batch" || name === "change_preview") {
            const base = (await preview.invokeCommand(name, { ...params, rev: 0 })) as object;
            return { ...base, rev: params.rev };
          }
          if (name === "proposal_list")
            return suggestions.map((p) => (p.id === saved ? { ...p, status: "committed" } : p));
          if (name === "entity_propose") return { id: "p-own" };
          if (name === "changes_commit") {
            committed(params.proposal_id);
            if (commitMs > 0) await new Promise((resolve) => setTimeout(resolve, commitMs));
            saved = String(params.proposal_id);
            head = 2;
            return { rev: head };
          }
          return preview.invokeCommand(name, params);
        },
      };
      render(<App client={client} />);
      const chat = within(await screen.findByRole("main", { name: "Agent chat" }));
      return { committed, chat };
    }

    async function editInChat() {
      const { committed, chat } = await open();
      const card = async (name: string) =>
        within(await chat.findByRole("article", { name: `Suggestion for ${name}` }));
      const edited = await card("Game title");
      const box = await edited.findByRole<HTMLInputElement>("textbox", { name: "Offset" });
      fireEvent.change(box, { target: { value: "13" } });
      return { committed, card, edited, box };
    }

    /** The open record's suggestions in Records, the first of them edited, and its own box. */
    async function editInRecords(suggestions?: readonly ProposalSummary[], commitMs?: number) {
      const { committed, chat } = await open(suggestions, commitMs);
      await pick(/Game title/);
      const records = within(screen.getByLabelText("Records panel"));
      const cards = (await records.findAllByRole("article")).map((card) => within(card));
      const [first] = cards;
      if (!first) throw new Error("no suggestion");
      const box = await first.findByRole<HTMLInputElement>("textbox", { name: "Offset" });
      fireEvent.change(box, { target: { value: "13" } });
      await first.findByRole("button", { name: "Approve with edits" });
      const own = records.getAllByRole("textbox", { name: "Offset" }).at(-1) as HTMLElement;
      return { committed, chat, records, cards, own };
    }
    const WORDS = "This makes your edits on the suggestion for Game title out of date.";

    it("asks before approving another suggestion, and keeps them unless told otherwise", async () => {
      const { committed, card, box } = await editInChat();
      const other = await card("Header Entry Point");
      const approve = other.getByRole<HTMLButtonElement>("button", { name: "Approve" });
      await waitFor(() => expect(approve.disabled).toBe(false));
      fireEvent.click(approve);
      expect(within(await screen.findByRole("dialog")).getByText(WORDS)).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Keep editing" }));
      await waitFor(() => expect(prompt()).toBeNull());
      expect(box.value).toBe("13");
      expect(committed).not.toHaveBeenCalled();

      fireEvent.click(approve);
      fireEvent.click(await screen.findByRole("button", { name: "Save anyway" }));
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-entry"));
    });

    it("doesn't ask when approving that same suggestion, or opening a record", async () => {
      const { committed, edited } = await editInChat();
      await pick(/Header Entry Point/);
      expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
      expect(prompt()).toBeNull();

      const approve = edited.getByRole<HTMLButtonElement>("button", { name: "Approve with edits" });
      await waitFor(() => expect(approve.disabled).toBe(false));
      fireEvent.click(approve);
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-own"));
      expect(prompt()).toBeNull();
    });

    it("asks before a record's own edits are saved, and says what else would be lost", async () => {
      const { committed } = await editInChat();
      await pick(/Header Complement Check/);
      const records = within(screen.getByLabelText("Records panel"));
      const own = await records.findByRole("textbox", { name: "Offset" });
      fireEvent.change(own, { target: { value: "200" } });
      fireEvent.click(await records.findByRole("button", { name: "Save" }));
      expect(within(await screen.findByRole("dialog")).getByText(WORDS)).toBeTruthy();
      expect(committed).not.toHaveBeenCalled();
      fireEvent.click(screen.getByRole("button", { name: "Save anyway" }));
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-own"));
    });

    it("doesn't ask when approving that same suggestion in Records, with its edits", async () => {
      const { committed } = await editInChat();
      await pick(/Game title/);
      const records = within(screen.getByLabelText("Records panel"));
      const approve = await records.findByRole<HTMLButtonElement>("button", {
        name: "Approve with edits",
      });
      await waitFor(() => expect(approve.disabled).toBe(false));
      fireEvent.click(approve);
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-own"));
      expect(prompt()).toBeNull();
    });

    it("doesn't say saving the record loses its own edits, only the card's", async () => {
      const { committed, records, own } = await editInRecords();
      fireEvent.change(own, { target: { value: "200" } });
      fireEvent.click(await records.findByRole("button", { name: "Save" }));
      const question = within(await screen.findByRole("dialog"));
      expect(question.getByText(WORDS)).toBeTruthy();
      expect(committed).not.toHaveBeenCalled();
      fireEvent.click(question.getByRole("button", { name: "Save anyway" }));
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-own"));
    });

    it("names the card in Records whose edits approving another there puts out of date", async () => {
      const { committed, cards } = await editInRecords([
        suggestion("p-title", "hdr-title", 14),
        suggestion("p-other", "hdr-title", 15),
      ]);
      const approve = cards[1]?.getByRole("button", { name: "Approve" }) as HTMLButtonElement;
      await waitFor(() => expect(approve.disabled).toBe(false));
      fireEvent.click(approve);
      const question = within(await screen.findByRole("dialog"));
      expect(question.getByText(WORDS)).toBeTruthy();
      fireEvent.click(question.getByRole("button", { name: "Save anyway" }));
      await waitFor(() => expect(committed).toHaveBeenCalledWith("p-other"));
    });

    it("counts a suggestion edited in Records and in the chat once", async () => {
      const { chat, records, own } = await editInRecords();
      const copy = within(chat.getByRole("article", { name: "Suggestion for Game title" }));
      const box = await copy.findByRole("textbox", { name: "Offset" });
      fireEvent.change(box, { target: { value: "12" } });
      fireEvent.change(own, { target: { value: "200" } });
      fireEvent.click(await records.findByRole("button", { name: "Save" }));
      expect(within(await screen.findByRole("dialog")).getByText(WORDS)).toBeTruthy();
    });

    it("warns about the record before leaving it, but not about its suggestion, which is kept", async () => {
      const { own } = await editInRecords();
      fireEvent.change(own, { target: { value: "200" } });
      await screen.findByText("1 change, not saved");
      await pick(/Header Entry Point/);
      const question = within(
        await screen.findByRole("dialog", { name: "Discard unsaved edits?" }),
      );
      const words = "Your changes to this record haven't been saved. Leaving now loses them.";
      expect(question.getByText(words)).toBeTruthy();
      fireEvent.click(question.getByRole("button", { name: "Discard edits" }));
      expect(await screen.findByRole("heading", { name: /Header Entry Point/ })).toBeTruthy();
    });

    describe("and where keyboard focus goes", () => {
      const FADE_MS = 200;
      const status = () => screen.getByText("No changes", { selector: "output[tabindex]" });
      // The question fades out in a browser, and keeps focus until it is gone.
      beforeEach(() => {
        Element.prototype.getAnimations = function () {
          const finished = new Promise((resolve) => setTimeout(resolve, FADE_MS));
          const fades = this.matches("[role=dialog]");
          return fades ? [{ finished, pending: false, playState: "running" } as never] : [];
        };
      });
      afterEach(() => {
        Reflect.deleteProperty(Element.prototype, "getAnimations");
      });
      const TWO_HERE = [
        suggestion("p-title", "hdr-title", 14),
        suggestion("p-other", "hdr-title", 15),
      ];

      async function press(action: "Save" | "Approve", commitMs: number) {
        const { committed, records, cards, own } = await editInRecords(TWO_HERE, commitMs);
        if (action === "Save") fireEvent.change(own, { target: { value: "200" } });
        const button =
          action === "Save"
            ? await records.findByRole<HTMLButtonElement>("button", { name: "Save" })
            : (cards[1]?.getByRole("button", { name: "Approve" }) as HTMLButtonElement);
        await waitFor(() => expect(button.disabled).toBe(false));
        button.focus();
        fireEvent.click(button);
        const question = within(await screen.findByRole("dialog"));
        await waitFor(() => expect(document.activeElement?.closest("[role=dialog]")).toBeTruthy());
        const answer = (name: string) => {
          const choice = question.getByRole("button", { name });
          choice.focus();
          fireEvent.click(choice);
        };
        return { committed, button, answer };
      }

      it.each([
        ["Save", 0],
        ["Save", 600],
        ["Approve", 0],
        ["Approve", 600],
      ] as const)("lands on the status line after %s takes %i ms", async (action, commitMs) => {
        const { committed, answer } = await press(action, commitMs);
        answer("Save anyway");
        await waitFor(() => expect(committed).toHaveBeenCalled());
        await screen.findByRole("heading", { name: /v2$/ }, { timeout: 3000 });
        await waitFor(() => expect(prompt()).toBeNull());
        await waitFor(() => expect(document.activeElement).toBe(status()));
      });

      it.each(["Save", "Approve"] as const)("goes back to %s on Keep editing", async (action) => {
        const { committed, button, answer } = await press(action, 0);
        answer("Keep editing");
        await waitFor(() => expect(prompt()).toBeNull());
        await waitFor(() => expect(document.activeElement).toBe(button));
        expect(committed).not.toHaveBeenCalled();
      });
    });
  });
});
