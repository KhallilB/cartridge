// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Profiler, StrictMode, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { EntityRecord } from "../inspector/model";
import { type StudioClient, createPreviewStudioClient } from "../ipc/client";
import { type MadeUpRecord, previewMadeUp } from "../ipc/madeUpPatrols";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import { ProposalCard } from "./ProposalCard";
import { ProposalReviewBar } from "./ProposalReviewBar";
import { createAdjustmentStore } from "./adjustments";
import { useHeldSuggestions } from "./useHeldSuggestions";
import { type SuggestedRecords, useSuggestedRecords } from "./useSuggestedRecords";

beforeEach(() => {
  window.innerWidth = 1440;
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const none = { min: null, max: null, readonly: false };
const SCHEMA: EntitySchema = {
  id: "lamps",
  label: "Lamps",
  fields: [
    { name: "name", label: "Name", field_type: { kind: "text", max_len: 12 }, constraints: none },
    {
      name: "glow",
      label: "Glow",
      field_type: { kind: "u8" },
      constraints: { min: 0, max: 99, readonly: false },
    },
    { name: "wick", label: "Wick", field_type: { kind: "pointer" }, constraints: none },
  ],
};
const LAMPS = ["EMBER", "COAL"];
const lamp = (id: string): MadeUpRecord => ({
  schema_id: "lamps",
  id,
  fields: {
    name: { kind: "text", value: LAMPS[Number(id)] },
    glow: { kind: "u8", value: 10 },
    wick: { kind: "pointer", value: 8 },
  },
});

/** Suggests glow 20 and a new wick for one lamp. */
const suggest = (id: string, lampId: string, more: Partial<ProposalSummary> = {}) => ({
  id,
  project_id: "one",
  request_id: id,
  expected_revision: 0,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    schema_id: "lamps",
    entity_id: lampId,
    fields: { glow: { kind: "u8", value: 20 }, wick: { kind: "pointer", value: 16 } },
    patches: [{ offset: 16, bytes: [20] }],
  }),
  status: "pending" as ProposalSummary["status"],
  reject_reason: null as string | null,
  expires_at: 0,
  created_at: 0,
  ...more,
});

/** A studio with two projects, "one" and "two", that hold the same lamps and suggestions. */
function makeStudio(suggestions = [suggest("p-ember", "0"), suggest("p-coal", "1")]) {
  const preview = createPreviewStudioClient();
  const world = {
    head: 0,
    proposals: suggestions,
    rejectFails: false,
    opened: "",
    /** Awaited before a preview, a save, a rejection or a read of the project is answered. */
    preview: async () => {},
    commit: async () => {},
    reject: async () => {},
    reload: async () => {},
  };
  const sent = vi.fn();
  let seq = 0;
  const settle = (id: unknown, change: Partial<(typeof suggestions)[number]>) => {
    world.proposals = world.proposals.map((p) => (p.id === id ? { ...p, ...change } : p));
  };
  const invokeCommand: StudioClient["invokeCommand"] = async (name, params) => {
    const { project_id, rev = world.head } = params;
    if (/propose$|^changes_/.test(name)) sent(name, params.proposal_id ?? params.fields);
    switch (name) {
      case "project_list":
        return ["one", "two"].map((id) => ({
          id,
          title: `Game ${id}`,
          base_blob_sha256: "00".repeat(32),
          head_rev: world.head,
          created_at: 0,
          layer: 1,
          profile_id: null,
          profile_title: null,
          downgrade_reason: null,
          header: null,
        }));
      case "rom_library_list":
        return { items: [], next_offset: null };
      case "workspace_state_sync":
        return { ok: true };
      case "project_open":
      case "project_get": {
        const base = (await preview.invokeCommand("project_get", {})) as { project: object };
        world.opened = String(project_id);
        await world.reload();
        return { ...base, project: { ...base.project, id: project_id, head_rev: world.head } };
      }
      case "entity_schemas":
        return { project_id, rev, profile_id: "made-up", schemas: [SCHEMA] };
      case "entity_search": {
        const items = LAMPS.map((label, i) => ({ id: `${i}`, label }));
        const page = { offset: 0, limit: 50, truncated: false, next_offset: null };
        return { project_id, rev, schema_id: "lamps", items, total: items.length, ...page };
      }
      case "entity_get":
        return { project_id, rev, record: lamp(String(params.entity_id)), names: {}, limits: {} };
      case "entity_get_batch":
        return { project_id, rev, records: (params.entity_ids as string[]).map(lamp) };
      case "change_preview": {
        await world.preview();
        const view = (record: MadeUpRecord) => ({ record, names: {}, limits: {}, outcome: null });
        const records = previewMadeUp(
          params.edits,
          (_, id) => lamp(id),
          () => ({ view }),
        );
        return { project_id, rev, records };
      }
      case "proposal_list":
        return world.proposals.map((p) => ({ ...p, project_id }));
      case "entity_propose":
        return { id: "p-own" };
      case "changes_commit":
        await world.commit();
        settle(params.proposal_id, { status: "committed" });
        world.head += 1;
        return { rev: world.head };
      case "changes_reject":
        await world.reject();
        if (world.rejectFails) throw { code: "INTERNAL", message: "busy" };
        settle(params.proposal_id, { status: "rejected", reject_reason: String(params.reason) });
        return {};
      default:
        return preview.invokeCommand(name, params);
    }
  };
  /** Something outside this window changed the project. */
  const changeOutside = async (change: Partial<typeof world>) => {
    Object.assign(world, change);
    seq += 1;
    const event = { seq, kind: "proposal.created", payload: {}, timestamp_ms: 0 };
    await act(async () => preview.emitPreviewEvent?.({ ...event, project_id: "one" }));
  };
  const follow = (entity_id: string, project_id = "one") => {
    seq += 1;
    const payload = { entity_type: "lamps", entity_id, summary: "" };
    const event = { seq, kind: "agent.focus", payload, timestamp_ms: 0 };
    act(() => preview.emitPreviewEvent?.({ ...event, project_id }));
  };
  const client: StudioClient = { ...preview, mode: "tauri", invokeCommand };
  return { client, sent, settle, world, changeOutside, follow };
}

const question = () => screen.queryByRole("dialog", { name: /\?$/ });
const chat = () => screen.getByRole("main", { name: "Agent chat" });
const records = () => screen.getByLabelText("Records panel");
const cardIn = async (place: HTMLElement, name = "EMBER") =>
  within(await within(place).findByRole("article", { name: `Suggestion for ${name}` }));
type Card = Awaited<ReturnType<typeof cardIn>>;
const box = (card: Card, name: string) => card.findByRole<HTMLInputElement>("textbox", { name });
function type(input: HTMLElement, value: string) {
  act(() => input.focus());
  fireEvent.change(input, { target: { value } });
}

async function open(name: string) {
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const palette = await screen.findByRole("dialog", { name: "Find a record" });
  fireEvent.click(await within(palette).findByRole("button", { name: new RegExp(name) }));
}
const isOpen = (name: string) => within(records()).findByRole("heading", { level: 3, name });

async function start(studio = makeStudio()) {
  render(<App client={studio.client} initialProjectId="one" />);
  await screen.findByRole("main", { name: "Agent chat" });
  return studio;
}

/** Sets the glow of the suggestion for EMBER to 33 in Records. */
async function adjustInRecords(studio?: ReturnType<typeof makeStudio>) {
  const started = await start(studio);
  await open("EMBER");
  await isOpen("EMBER");
  const card = await cardIn(records());
  type(await box(card, "Glow"), "33");
  await card.findByRole("button", { name: "Approve with edits" });
  return { ...started, card };
}

const press = async (card: Card, name: string) => {
  const button = card.getByRole<HTMLButtonElement>("button", { name });
  await waitFor(() => expect(button.disabled).toBe(false));
  fireEvent.click(button);
};

async function openProject(title: string) {
  fireEvent.click(screen.getByRole("button", { name: "Project menu" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Open another game…" }));
  const library = await screen.findByRole("dialog");
  fireEvent.click(await within(library).findByRole("button", { name: `Open ${title}` }));
}

const OUTDATES = "This makes your edits on the suggestion for EMBER out of date.";
const LEAVES = "Your edits on the suggestion for EMBER haven't been saved. Leaving now loses them.";

/** Answers when told to. */
const gate = () => {
  let settle = { pass: () => {}, fail: (_: object) => {} };
  const answer = new Promise<void>((pass, fail) => {
    settle = { pass, fail };
  });
  // It can fail before anyone waits for it. Whoever does still hears of it.
  answer.catch(() => {});
  return { ...settle, wait: () => answer };
};
const BUSY = { code: "INTERNAL", message: "disk is full" };

describe("what a person changes in a suggestion", () => {
  it("keeps your changes when the card closes and opens again", async () => {
    await adjustInRecords();
    await open("COAL");
    await isOpen("COAL");
    await open("EMBER");
    await isOpen("EMBER");
    const card = await cardIn(records());
    expect((await box(card, "Glow")).value).toBe("33");
    expect(card.getByRole("button", { name: "Approve with edits" })).toBeTruthy();
  });

  it("shows the same changes in the chat and in Records", async () => {
    const { card } = await adjustInRecords();
    const other = await cardIn(chat());
    expect((await box(other, "Glow")).value).toBe("33");
    type(await box(other, "Glow"), "44");
    expect((await box(card, "Glow")).value).toBe("44");
    // The agent's own value again is no change, in either.
    type(await box(card, "Glow"), "20");
    expect(await other.findByRole("button", { name: "Approve" })).toBeTruthy();
  });

  it("leaves half-typed text and its focus alone when another value changes in the other card", async () => {
    const { card } = await adjustInRecords();
    const other = await cardIn(chat());
    const wick = await box(card, "Wick");
    type(wick, "0x0z");
    // Focus stays in the address box, as this only changes the value.
    fireEvent.change(await box(other, "Glow"), { target: { value: "44" } });
    await waitFor(async () => expect((await box(card, "Glow")).value).toBe("44"));
    expect(wick.value).toBe("0x0z");
    expect(document.activeElement).toBe(wick);
    // Text that isn't a value yet stays where it is typed.
    expect((await box(other, "Wick")).value).toBe("0x00000010");
  });

  it("replaces half-typed text, and its error, by a value typed in the other card", async () => {
    const { card } = await adjustInRecords();
    const other = await cardIn(chat());
    const wick = await box(card, "Wick");
    type(wick, "0x0z");
    const approve = card.getByRole<HTMLButtonElement>("button", { name: "Approve with edits" });
    expect(approve.disabled).toBe(true);
    type(await box(other, "Wick"), "0x20");
    expect(wick.value).toBe("0x00000020");
    await waitFor(() => expect(approve.disabled).toBe(false));
  });

  it("follows the other card back to an address typed here before", async () => {
    const { card } = await adjustInRecords();
    const [here, there] = [await box(card, "Wick"), await box(await cardIn(chat()), "Wick")];
    type(here, "0x1z");
    type(here, "0x10");
    type(there, "0x20");
    expect(here.value).toBe("0x00000020");
    type(there, "0x10");
    expect(here.value).toBe("0x00000010");
  });

  it("remembers a value you put back to what the game has", async () => {
    await start();
    await open("EMBER");
    await isOpen("EMBER");
    const first = await cardIn(records());
    fireEvent.click(await first.findByRole("button", { name: "Put glow back to 10" }));
    await first.findByRole("button", { name: "Approve with edits" });
    expect((await box(await cardIn(chat()), "Glow")).value).toBe("10");
    await open("COAL");
    await isOpen("COAL");
    await open("EMBER");
    await isOpen("EMBER");
    const again = await cardIn(records());
    expect((await box(again, "Glow")).value).toBe("10");
    expect(again.getByRole("button", { name: "Approve with edits" })).toBeTruthy();
  });

  it("does not ask about a suggestion when you leave a record", async () => {
    await adjustInRecords();
    await open("COAL");
    expect(await isOpen("COAL")).toBeTruthy();
    expect(question()).toBeNull();
  });

  it("still asks when you leave text that isn't a value yet, which its card can't keep", async () => {
    await start();
    await open("EMBER");
    await isOpen("EMBER");
    type(await box(await cardIn(records()), "Wick"), "0x0z");
    await open("COAL");
    expect(within(await screen.findByRole("dialog")).getByText(LEAVES)).toBeTruthy();
  });

  it("asks before a new version makes an adjusted suggestion out of date", async () => {
    const { sent } = await adjustInRecords();
    await open("COAL");
    await isOpen("COAL");
    await press(await cardIn(records(), "COAL"), "Approve");
    expect(within(await screen.findByRole("dialog")).getByText(OUTDATES)).toBeTruthy();
    expect(sent).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-coal"));
  });

  it("starts empty for another project", async () => {
    const studio = await adjustInRecords();
    await openProject("Game two");
    expect(
      within(await screen.findByRole("dialog", { name: /\?$/ })).getByText(LEAVES),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Discard edits" }));
    await waitFor(() => expect(question()).toBeNull());
    await waitFor(() => expect(studio.world.opened).toBe("two"));
    const card = await cardIn(chat());
    expect((await box(card, "Glow")).value).toBe("20");
    expect(card.getByRole("button", { name: "Approve" })).toBeTruthy();
  });

  it.each([
    ["Records", "the chat"],
    ["the chat", "Records"],
    ["Records", "Records"],
  ])("never asks about its own changes, adjusted in %s and approved in %s", async (from, to) => {
    const { sent } = await start();
    await open("EMBER");
    await isOpen("EMBER");
    const cardAt = (place: string) => cardIn(place === "Records" ? records() : chat());
    type(await box(await cardAt(from), "Glow"), "33");
    await press(await cardAt(to), "Approve with edits");
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
    expect(question()).toBeNull();
    const saved = { glow: { kind: "u8", value: 33 }, wick: { kind: "pointer", value: 16 } };
    expect(sent).toHaveBeenCalledWith("entity_propose", saved);
  });

  it("is forgotten once it is saved, even when the original can't be turned down", async () => {
    const studio = makeStudio();
    studio.world.rejectFails = true;
    await adjustInRecords(studio);
    const card = await cardIn(chat());
    await press(card, "Approve with edits");
    await card.findByText("Approved");
    // The chat's card shows what was saved, and the copy in Records is just out of date.
    expect(card.getByText("33")).toBeTruthy();
    await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
    await openProject("Game two");
    await waitFor(() => expect(studio.world.opened).toBe("two"));
    expect(question()).toBeNull();
  });

  it.each([
    ["out of date", { head: 1 }],
    ["approved", { proposals: [suggest("p-ember", "0", { status: "committed" })] }],
    ["rejected", { proposals: [suggest("p-ember", "0", { status: "rejected" })] }],
    ["gone", { proposals: [] }],
    ["expired", { proposals: [suggest("p-ember", "0", { expires_at: 1 })] }],
  ])("asks nothing about a suggestion that is %s", async (_, change) => {
    const studio = await adjustInRecords();
    await open("COAL");
    await isOpen("COAL");
    await studio.changeOutside(change);
    await openProject("Game two");
    await waitFor(() => expect(studio.world.opened).toBe("two"));
    expect(question()).toBeNull();
  });

  it("stays in Records out of date when you come back to it, until you reject it", async () => {
    const { changeOutside } = await adjustInRecords();
    await open("COAL");
    await isOpen("COAL");
    await changeOutside({ head: 1 });
    expect(within(records()).queryByRole("article")).toBeNull();
    await open("EMBER");
    await isOpen("EMBER");
    const card = await cardIn(records());
    expect((await box(card, "Glow")).value).toBe("33");
    expect(card.getByText(/^It was made for the original game/)).toBeTruthy();
    fireEvent.click(card.getByRole("button", { name: "Reject" }));
    await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
  });

  it("keeps the agent from moving the open record away from half-typed text", async () => {
    const { follow } = await start();
    await open("EMBER");
    await isOpen("EMBER");
    const wick = await box(await cardIn(records()), "Wick");
    fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
    fireEvent.change(wick, { target: { value: "0x0z" } });
    follow("1");
    expect(wick.isConnected).toBe(true);
    fireEvent.change(wick, { target: { value: "0x10" } });
    follow("1");
    expect(await isOpen("COAL")).toBeTruthy();
  });

  describe("and an agent that is followed", () => {
    const followNow = () => {
      fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
      act(() => (document.activeElement as HTMLElement).blur());
    };

    it("comes to the adjusted record and goes on again", async () => {
      const { follow } = await adjustInRecords();
      await open("COAL");
      await isOpen("COAL");
      followNow();
      follow("0");
      expect(await isOpen("EMBER")).toBeTruthy();
      expect((await box(await cardIn(records()), "Glow")).value).toBe("33");
      follow("1");
      expect(await isOpen("COAL")).toBeTruthy();
    });

    it.each([
      ["closed", () => fireEvent.click(screen.getByRole("button", { name: "Close side panel" }))],
      ["on Bytes", () => fireEvent.click(screen.getByRole("button", { name: "Bytes" }))],
    ])("opens the adjusted record when the panel is %s", async (_, leave) => {
      const { follow } = await adjustInRecords();
      await open("COAL");
      await isOpen("COAL");
      leave();
      const panel = { name: "Records panel" };
      await waitFor(() => expect(screen.queryByRole("complementary", panel)).toBeNull());
      followNow();
      follow("0");
      expect(await screen.findByRole("complementary", panel)).toBeTruthy();
      expect(await isOpen("EMBER")).toBeTruthy();
    });

    it("moves on from a suggestion adjusted only in the chat", async () => {
      const { follow } = await start();
      await open("EMBER");
      await isOpen("EMBER");
      type(await box(await cardIn(chat()), "Glow"), "33");
      followNow();
      follow("1");
      expect(await isOpen("COAL")).toBeTruthy();
    });
  });

  describe("and an agent that is followed while one is decided", () => {
    const shownRecord = () =>
      within(records()).getByRole("heading", { level: 3, hidden: true }).textContent;
    /** Follows with the keyboard outside the panel, so that can't be what holds the agent. */
    const moveAgent = (follow: (id: string) => void) => {
      act(() => (document.activeElement as HTMLElement).blur());
      follow("1");
      expect(document.activeElement).toBe(document.body);
    };
    const expectFree = async (follow: (id: string) => void) => {
      moveAgent(follow);
      expect(await isOpen("COAL")).toBeTruthy();
    };

    /** EMBER set to 33 in Records, with After held back until `after` passes. */
    async function waitingForAfter() {
      const studio = await start();
      await open("EMBER");
      await isOpen("EMBER");
      const card = await cardIn(records());
      const glow = await box(card, "Glow");
      const after = gate();
      studio.world.preview = after.wait;
      type(glow, "33");
      fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
      return { ...studio, card, after };
    }

    it("waits after Save anyway until the suggestion is saved", async () => {
      const { card, after, follow, sent } = await waitingForAfter();
      type(await box(await cardIn(chat(), "COAL"), "Glow"), "33");
      await press(card, "Approve with edits");
      const yes = await screen.findByRole("button", { name: "Save anyway" });
      // The agent moves in the same step as the answer.
      act(() => {
        fireEvent.click(yes);
        follow("1");
      });
      expect(shownRecord()).toBe("EMBER");
      await waitFor(() => expect(question()).toBeNull());
      moveAgent(follow);
      expect(shownRecord()).toBe("EMBER");
      expect(sent).not.toHaveBeenCalled();
      after.pass();
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      await expectFree(follow);
    });

    it("waits after a direct press until the suggestion is saved", async () => {
      const { card, after, follow, sent } = await waitingForAfter();
      await press(card, "Approve with edits");
      moveAgent(follow);
      expect(shownRecord()).toBe("EMBER");
      expect(sent).not.toHaveBeenCalled();
      after.pass();
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      await expectFree(follow);
    });

    it("waits in a project opened later too", async () => {
      const { follow, world } = await start();
      await openProject("Game two");
      await waitFor(() => expect(world.opened).toBe("two"));
      await cardIn(chat());
      await open("EMBER");
      await isOpen("EMBER");
      const reject = gate();
      world.reject = reject.wait;
      fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
      await press(await cardIn(records()), "Reject");
      moveAgent((id) => follow(id, "two"));
      expect(shownRecord()).toBe("EMBER");
      reject.pass();
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      await expectFree((id) => follow(id, "two"));
    });

    it("may move again after a save that failed", async () => {
      const { card, after, follow, world } = await waitingForAfter();
      const commit = gate();
      world.commit = commit.wait;
      await press(card, "Approve with edits");
      after.pass();
      await card.findByText("Saving");
      moveAgent(follow);
      expect(shownRecord()).toBe("EMBER");
      commit.fail(BUSY);
      await card.findByText("disk is full");
      await expectFree(follow);
    });

    it("may move again after a rejection", async () => {
      const { card, after, follow, world } = await waitingForAfter();
      const reject = gate();
      world.reject = reject.wait;
      await press(card, "Reject");
      moveAgent(follow);
      expect(shownRecord()).toBe("EMBER");
      reject.pass();
      // Reading a record asks for a preview too.
      after.pass();
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      await expectFree(follow);
    });
  });

  describe("and a question about them that is open", () => {
    /** Presses Approve on EMBER in Records, which asks about COAL, adjusted in the chat. */
    async function askWhileFollowed() {
      const studio = await start();
      await open("EMBER");
      await isOpen("EMBER");
      type(await box(await cardIn(chat(), "COAL"), "Glow"), "33");
      fireEvent.click(screen.getByRole("button", { name: "Follow agent" }));
      act(() => (document.activeElement as HTMLElement).blur());
      const approve = (await cardIn(records())).getByRole<HTMLButtonElement>("button", {
        name: "Approve",
      });
      await waitFor(() => expect(approve.disabled).toBe(false));
      // The agent moves before the question is even drawn.
      act(() => {
        fireEvent.click(approve);
        studio.follow("1");
      });
      const dialog = within(await screen.findByRole("dialog", { name: "Save a new version?" }));
      studio.follow("1");
      // Everything behind the question is hidden from roles.
      expect(within(records()).getByRole("heading", { level: 3, hidden: true }).textContent).toBe(
        "EMBER",
      );
      return { ...studio, dialog };
    }

    it("keeps the agent where it is until it is answered, and then saves", async () => {
      const { dialog, sent, follow } = await askWhileFollowed();
      fireEvent.click(dialog.getByRole("button", { name: "Save anyway" }));
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-ember"));
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      act(() => (document.activeElement as HTMLElement).blur());
      follow("1");
      expect(await isOpen("COAL")).toBeTruthy();
    });

    it("lets the agent move again after Keep editing", async () => {
      const { dialog, sent, follow } = await askWhileFollowed();
      fireEvent.click(dialog.getByRole("button", { name: "Keep editing" }));
      await waitFor(() => expect(question()).toBeNull());
      act(() => (document.activeElement as HTMLElement).blur());
      follow("1");
      expect(await isOpen("COAL")).toBeTruthy();
      expect(sent).not.toHaveBeenCalled();
    });
  });

  it("asks before approving when the other card has half-typed text", async () => {
    const { sent } = await start();
    await open("EMBER");
    await isOpen("EMBER");
    type(await box(await cardIn(records()), "Wick"), "0x0z");
    await press(await cardIn(chat()), "Approve");
    expect(within(await screen.findByRole("dialog")).getByText(OUTDATES)).toBeTruthy();
    expect(sent).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-ember"));
  });

  it("keeps the focus in the chat after Save anyway there", async () => {
    const { sent } = await start();
    await open("EMBER");
    await isOpen("EMBER");
    type(await box(await cardIn(records()), "Wick"), "0x0z");
    const approve = (await cardIn(chat())).getByRole("button", { name: "Approve" });
    act(() => approve.focus());
    fireEvent.click(approve);
    const yes = await screen.findByRole("button", { name: "Save anyway" });
    act(() => yes.focus());
    // It is saved before the question has faded out.
    let faded = () => {};
    const finished = new Promise<void>((done) => {
      faded = done;
    });
    Element.prototype.getAnimations = function () {
      const isIt = this.matches("[role=dialog]");
      return isIt ? [{ finished, pending: false, playState: "running" } as never] : [];
    };
    fireEvent.click(yes);
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-ember"));
    await waitFor(() => expect(approve.isConnected).toBe(false));
    await act(async () => faded());
    await waitFor(() => expect(question()).toBeNull());
    Reflect.deleteProperty(Element.prototype, "getAnimations");
    await waitFor(() => expect(document.activeElement).not.toBe(document.body));
    expect(chat().contains(document.activeElement)).toBe(true);
  });

  describe("while it is being decided", () => {
    const buttons = (card: Card) =>
      card.getAllByRole<HTMLButtonElement>("button", { name: /^(Approve|Reject)/ });
    const isLocked = (card: Card) => buttons(card).every(({ disabled }) => disabled);
    const isFree = (card: Card) => buttons(card).every(({ disabled }) => !disabled);

    /** Glow 35 typed in the chat, with the same suggestion open in Records. */
    async function both(studio = makeStudio()) {
      await start(studio);
      await open("EMBER");
      await isOpen("EMBER");
      const [here, there] = [await cardIn(chat()), await cardIn(records())];
      type(await box(here, "Glow"), "35");
      await there.findByRole("button", { name: "Approve with edits" });
      return { ...studio, here, there };
    }
    const saved = { glow: { kind: "u8", value: 35 }, wick: { kind: "pointer", value: 16 } };

    it("saves only what the pressed card showed", async () => {
      const { here, there, sent } = await both();
      const glow = await box(there, "Glow");
      fireEvent.click(here.getByRole("button", { name: "Approve with edits" }));
      type(glow, "44");
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      expect(sent).toHaveBeenCalledWith("entity_propose", saved);
    });

    it("isn't approved by a press that comes before a newer value is on the card", async () => {
      const { here, there, sent } = await both();
      const [glow, approve] = [await box(there, "Glow"), buttons(here).at(-1) as HTMLElement];
      act(() => (document.activeElement as HTMLElement).blur());
      act(() => {
        fireEvent.change(glow, { target: { value: "44" } });
        fireEvent.click(approve);
      });
      expect(isFree(there)).toBe(true);
      expect((await box(here, "Glow")).value).toBe("44");
      await press(here, "Approve with edits");
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      expect(sent).toHaveBeenCalledWith("entity_propose", {
        ...saved,
        glow: { kind: "u8", value: 44 },
      });
    });

    it("takes no other value while the save runs", async () => {
      const { here, there, sent, world } = await both();
      const commit = gate();
      world.commit = commit.wait;
      await press(here, "Approve with edits");
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      for (const card of [here, there]) {
        expect((await box(card, "Glow")).readOnly).toBe(true);
        expect((await box(card, "Glow")).value).toBe("35");
        expect(isLocked(card)).toBe(true);
        expect(card.getByText("Saving")).toBeTruthy();
      }
      commit.pass();
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
    });

    it("offers no Approve anywhere between the save and the reload", async () => {
      const { here, there, world, sent } = await both();
      const reload = gate();
      world.reload = reload.wait;
      await press(here, "Approve with edits");
      await here.findByText("Approved");
      expect(sent).toHaveBeenCalledWith("changes_reject", "p-ember");
      expect(isLocked(there)).toBe(true);
      expect((await box(there, "Glow")).value).toBe("35");
      reload.pass();
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
    });

    it("is free again, with its changes, when saving fails", async () => {
      const { here, there, world } = await both();
      world.commit = async () => {
        throw BUSY;
      };
      await press(here, "Approve with edits");
      await here.findByText("disk is full");
      for (const card of [here, there]) {
        await waitFor(() => expect(isFree(card)).toBe(true));
        expect((await box(card, "Glow")).value).toBe("35");
      }
      act(() => (document.activeElement as HTMLElement).blur());
      type(await box(there, "Glow"), "44");
      expect((await box(here, "Glow")).value).toBe("44");
    });

    it("is free again when its card closes before anything was sent", async () => {
      const { here, there, sent, world } = await both();
      await waitFor(() => expect(isFree(there)).toBe(true));
      // After never catches up, so the press goes on waiting for it.
      world.preview = gate().wait;
      type(await box(there, "Glow"), "36");
      await press(there, "Approve with edits");
      expect(isLocked(here)).toBe(true);
      await open("COAL");
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
      await waitFor(() => expect(isFree(here)).toBe(true));
      expect(sent).not.toHaveBeenCalled();
    });

    it("is free again when its card closed and saving then fails", async () => {
      const { here, there, sent, world } = await both();
      const commit = gate();
      world.commit = commit.wait;
      await press(there, "Approve with edits");
      await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
      await open("COAL");
      await isOpen("COAL");
      expect(isLocked(here)).toBe(true);
      commit.fail(BUSY);
      await waitFor(() => expect(isFree(here)).toBe(true));
      expect((await box(here, "Glow")).value).toBe("35");
    });

    it.each(["the chat", "Records"])("locks both while it is rejected in %s", async (place) => {
      const { here, there, world } = await both();
      const [reject, reload] = [gate(), gate()];
      world.reject = reject.wait;
      world.reload = reload.wait;
      const [pressed, other] = place === "Records" ? [there, here] : [here, there];
      await press(pressed, "Reject");
      expect(isLocked(other)).toBe(true);
      reject.pass();
      await act(() => new Promise((done) => setTimeout(done, 50)));
      expect(isLocked(other)).toBe(true);
      reload.pass();
      await waitFor(() => expect(within(records()).queryByRole("article")).toBeNull());
    });
  });
});

describe("a card that asks first", () => {
  /** One card under StrictMode, which runs every effect twice. Approve waits for `answer`. */
  async function showCard() {
    const { client, sent } = makeStudio();
    const adjustments = createAdjustmentStore();
    let answer = () => {};
    const { unmount } = render(
      <StrictMode>
        <ProposalCard
          projectId="one"
          headRev={0}
          schemas={[SCHEMA]}
          proposal={suggest("p-ember", "0")}
          client={client}
          adjustments={adjustments}
          onBeforeApprove={(run) => {
            answer = run;
          }}
        />
      </StrictMode>,
    );
    const card = await cardIn(document.body);
    await press(card, "Approve");
    return { card, sent, adjustments, unmount, answer: () => act(() => answer()) };
  }

  it("saves once it is answered", async () => {
    const { sent, answer } = await showCard();
    answer();
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-ember"));
  });

  it("never locks its suggestion once it is closed", async () => {
    const { sent, adjustments, unmount, answer } = await showCard();
    unmount();
    answer();
    expect(adjustments.decision("p-ember")).toBeUndefined();
    expect(sent).not.toHaveBeenCalled();
  });

  it("says why nothing was saved when a value changed meanwhile, and can be pressed again", async () => {
    const { card, sent, adjustments, answer } = await showCard();
    const newer = { "lamps:0": { glow: { kind: "u8", value: 44 } } } as const;
    act(() => adjustments.set("p-ember", () => newer, "EMBER"));
    answer();
    expect(card.getByText(/^Nothing was saved, because a value changed/)).toBeTruthy();
    expect(sent).not.toHaveBeenCalled();
    await press(card, "Approve with edits");
    answer();
    await waitFor(() => expect(sent).toHaveBeenCalledWith("changes_commit", "p-own"));
    expect(card.queryByText(/^Nothing was saved/)).toBeNull();
  });
});

describe("the adjustment store", () => {
  const value = { kind: "u8", value: 1 } as const;

  it("drops a record whose last change is undone", () => {
    const store = createAdjustmentStore();
    store.set("p", () => ({ a: { glow: value }, b: { glow: value } }), "EMBER");
    store.set("p", (old) => ({ ...old, a: {} }));
    expect(store.get("p")).toEqual({ b: { glow: value } });
    store.set("p", () => ({ b: {} }));
    expect(store.all().size).toBe(0);
  });

  it("takes no change and no second decision until the first has ended", () => {
    const store = createAdjustmentStore();
    const before = { a: { glow: value } };
    store.set("p", () => before, "EMBER");
    const decision = store.decide("p", "approve");
    store.set("p", () => ({ a: { glow: { kind: "u8", value: 2 } } }));
    expect(store.decide("p", "reject")).toBeNull();
    expect(store.get("p")).toEqual(before);
    decision?.saved();
    expect(store.all().size).toBe(0);
    expect(store.get("p")).toEqual(before);
    decision?.end();
    expect(store.get("p")).toEqual({});
    // One that fails gives back what was there before it, not what came meanwhile.
    store.set("p", () => before);
    const failing = store.decide("p", "approve");
    store.set("p", () => ({ a: { glow: { kind: "u8", value: 2 } } }));
    failing?.end();
    expect(store.get("p")).toEqual(before);
    // Ending it again leaves a later one alone.
    store.decide("p", "reject");
    decision?.end();
    expect(store.decision("p")?.kind).toBe("reject");
  });

  const told = (suggestionId: string | null, ...names: string[]) => ({
    ...{ suggestionId, schemaId: "lamps", entityId: "0" },
    fields: names.map((name) => [name, value] as const),
  });
  const two = { kind: "u8", value: 2 } as const;

  it("knows what a message told of a suggestion, and what changed since", () => {
    const store = createAdjustmentStore();
    expect(store.isUntold("p")).toBe(false);
    store.set("p", () => ({ "lamps:0": { glow: value } }), "EMBER");
    expect(store.isUntold("p")).toBe(true);
    store.sending([told(null, "glow")])(false);
    expect(store.isUntold("p")).toBe(true);
    store.sending([told("p", "glow")])(false);
    expect(store.isUntold("p")).toBe(false);
    // A later message about something else takes nothing back.
    store.sending([])(false);
    expect(store.isUntold("p")).toBe(false);
    store.set("p", () => ({ "lamps:0": { glow: two } }));
    expect(store.isUntold("p")).toBe(true);
    store.set("p", () => ({ "lamps:0": { glow: value } }));
    expect(store.isUntold("p")).toBe(false);
    // Nor did it hear of a change that the message left out.
    store.set("p", () => ({ "lamps:0": { wick: null, glow: value } }));
    store.sending([told("p", "glow")])(false);
    expect(store.isUntold("p")).toBe(true);
    store.sending([told("p", "glow", "wick")])(false);
    expect(store.isUntold("p")).toBe(false);
    store.setHalfTyped({}, { id: "p", errors: {} });
    expect(store.isUntold("p")).toBe(true);
  });

  it("puts the earlier copy back when a later message fails, unless it was let go of", () => {
    const store = createAdjustmentStore();
    const set = (to: typeof value | typeof two) =>
      store.set("p", () => ({ "lamps:0": { glow: to } }), "EMBER");
    set(value);
    store.sending([told("p", "glow")])(false);
    set(two);
    store.sending([told("p", "glow")])(true);
    expect(store.isUntold("p")).toBe(true);
    set(value);
    expect(store.isUntold("p")).toBe(false);
    const answer = store.sending([told("p", "glow")]);
    store.forget("p");
    answer(true);
    expect(store.isUntold("p")).toBe(false);
  });

  it("redraws Records only for the suggestions in it", async () => {
    const { client } = makeStudio();
    const adjustments = createAdjustmentStore();
    const drawn = vi.fn();
    const two = [suggest("p-ember", "0"), suggest("p-second", "0")];
    render(
      <Profiler id="records" onRender={drawn}>
        <ProposalReviewBar
          projectId="one"
          headRev={0}
          schema={SCHEMA}
          record={lamp("0") as EntityRecord}
          proposals={two}
          client={client}
          adjustments={adjustments}
        />
      </Profiler>,
    );
    await screen.findAllByRole("textbox", { name: "Glow" });
    drawn.mockClear();
    act(() => adjustments.set("p-coal", () => ({ "lamps:1": { glow: value } }), "COAL"));
    expect(drawn).not.toHaveBeenCalled();
    act(() => adjustments.set("p-ember", () => ({ "lamps:0": { glow: value } }), "EMBER"));
    expect(drawn).toHaveBeenCalled();
  });

  it("notifies listeners when a failed send rolls back told", () => {
    const store = createAdjustmentStore();
    store.set("p", () => ({ "lamps:0": { glow: value } }), "EMBER");
    const answer = store.sending([told("p", "glow")]);
    const heard = vi.fn();
    store.subscribe(heard);
    answer(true);
    expect(heard).toHaveBeenCalledTimes(1);
    expect(store.isUntold("p")).toBe(true);
    // Rolling back again does nothing and does not notify.
    heard.mockClear();
    answer(true);
    expect(heard).not.toHaveBeenCalled();
  });

  it("restores silently replaced adjustments and re-holds the suggestion when the send fails", () => {
    const store = createAdjustmentStore();
    store.set("p-old", () => ({ "lamps:0": { glow: value } }), "EMBER");
    const done = store.sending([told("p-old", "glow")]);
    const proposals = [
      suggest("p-old", "0", { status: "rejected", reject_reason: "replaced_by:p-new" }),
      suggest("p-new", "0"),
    ];
    let shown: readonly ProposalSummary[] = [];
    function Harness() {
      shown = useHeldSuggestions(proposals, store, 0, {
        id: null,
        isChanging: () => false,
        onNewer: () => {},
      });
      return null;
    }
    render(<Harness />);
    // While the send is in flight, p-old is silently replaced and not listed as unsaved.
    expect(shown.find((p) => p.id === "p-old")?.status).toBe("rejected");
    expect(store.all().has("p-old")).toBe(false);

    // When the send fails, p-old's adjustments are restored and p-old is held again.
    act(() => done(true));
    expect(store.all().has("p-old")).toBe(true);
    expect(store.get("p-old")).toEqual({ "lamps:0": { glow: value } });
    expect(store.isUntold("p-old")).toBe(true);
    expect(shown.find((p) => p.id === "p-old")?.status).toBe("pending");

    // Once a later send succeeds, the deferred snapshot is cleared and never restored.
    const second = store.sending([told("p-old", "glow")]);
    act(() => store.forgetReplaced("p-old"));
    act(() => second(false));
    act(() => second(true));
    expect(store.all().has("p-old")).toBe(false);
    expect(store.isUntold("p-old")).toBe(false);
  });

  it("forgets adjusted suggestions on silent replacement and notices decision end while another decides", () => {
    const store = createAdjustmentStore();
    store.set("p-a", () => ({ "lamps:0": { glow: value } }), "EMBER");
    store.sending([told("p-a", "glow")])(false);
    const decA = store.decide("p-a", "approve");
    const decB = store.decide("p-b", "approve");
    expect(decA).not.toBeNull();
    expect(decB).not.toBeNull();

    const proposals = [
      suggest("p-a", "0", { status: "rejected", reject_reason: "replaced_by:p-a2" }),
      suggest("p-a2", "0"),
      suggest("p-b", "1"),
    ];
    const onNewer = vi.fn();
    let shown: readonly ProposalSummary[] = [];
    function Harness() {
      const [openId, setOpenId] = useState<string | null>("p-a");
      shown = useHeldSuggestions(proposals, store, 0, {
        id: openId,
        isChanging: () => false,
        onNewer: (next) => {
          onNewer(next);
          setOpenId(next);
        },
      });
      return null;
    }
    render(<Harness />);
    // While p-a is deciding, it stays held and is not forgotten yet.
    expect(shown.find((p) => p.id === "p-a")?.status).toBe("pending");
    expect(onNewer).not.toHaveBeenCalled();

    // Ending p-a while p-b is STILL deciding must update useHeldSuggestions for p-a.
    act(() => decA?.end());
    expect(onNewer).toHaveBeenCalledWith("p-a2");
    expect(store.all().has("p-a")).toBe(false);
    expect(shown.find((p) => p.id === "p-a")?.status).toBe("rejected");
    act(() => decB?.end());
  });

  it("keeps multi-record half-typed and same-tick raw errors apart in useSuggestedRecords", () => {
    const store = createAdjustmentStore();
    const { client } = makeStudio();
    let api: SuggestedRecords | null = null;
    const suggested = [
      { schemaId: "lamps", entityId: "0", fields: { glow: value } },
      { schemaId: "lamps", entityId: "1", fields: { glow: value } },
    ];
    function Harness() {
      api = useSuggestedRecords({
        client,
        projectId: "one",
        proposalId: "p-multi",
        adjustments: store,
        subject: "2 lamps",
        rev: 0,
        suggested,
        schemas: [SCHEMA],
        open: true,
        asSuggested: false,
      });
      return null;
    }
    render(<Harness />);
    const [r0, r1] = api!.records;
    expect(r0).toBeDefined();
    expect(r1).toBeDefined();

    // Half-typed on record 0 must survive record 1 blurring (field === null).
    act(() => api!.onHalfTyped(r0!, "glow"));
    act(() => api!.onHalfTyped(r1!, null));
    const entry = [...store.halfTyped().values()][0];
    expect(entry?.errors["lamps:0"]?.glow).toBe("Half typed");

    // Two same-tick onRawError calls on different records must both be kept.
    act(() => {
      api!.onRawError(r0!, "wick", "bad wick 0");
      api!.onRawError(r1!, "wick", "bad wick 1");
    });
    const afterRaw = [...store.halfTyped().values()][0];
    expect(afterRaw?.errors["lamps:0"]?.wick).toBe("bad wick 0");
    expect(afterRaw?.errors["lamps:1"]?.wick).toBe("bad wick 1");
    expect(afterRaw?.errors["lamps:0"]?.glow).toBe("Half typed");

    // Clearing record 0's half-typed leaves raw errors intact.
    act(() => api!.onHalfTyped(r0!, null));
    const afterClear = [...store.halfTyped().values()][0];
    expect(afterClear?.errors["lamps:0"]?.glow).toBeUndefined();
    expect(afterClear?.errors["lamps:0"]?.wick).toBe("bad wick 0");
    expect(afterClear?.errors["lamps:1"]?.wick).toBe("bad wick 1");
  });
});
