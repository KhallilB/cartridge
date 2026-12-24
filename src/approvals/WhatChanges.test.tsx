// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatProposalCard } from "../chat/ChatProposalCard";
import type { StudioClient } from "../ipc/client";
import type { ProposalSummary } from "../ipc/types";

afterEach(cleanup);

type Params = Record<string, unknown>;
interface Part {
  readonly offset: number;
  readonly bytes: readonly number[];
  readonly name: string;
  readonly number?: boolean;
  readonly can_be_negative?: boolean;
}

const GAME_BYTES = 0x4000;
const LIVES: Part = { offset: 0x200, bytes: [5], name: "Lives at the start", number: true };
const DOOR: Part = { offset: 0x300, bytes: [0xab, 0xcd, 0xef], name: "Where the door leads" };
const SENTENCE = "You start with 5 lives.";

/** A game of 0x11 with these bytes in it. `read` can answer or fail instead. */
function makeStudio(bytes: Record<number, readonly number[]> = {}, read?: (at: number) => void) {
  const game = Array.from({ length: GAME_BYTES }, () => 0x11);
  for (const [at, some] of Object.entries(bytes)) game.splice(Number(at), some.length, ...some);
  const invoke = vi.fn(async (name: string, params: Params) => {
    if (name === "changes_commit") return { rev: 2 };
    if (name !== "rom_read_region") return {};
    const [offset, len] = [Number(params.offset), Number(params.len)];
    read?.(offset);
    const { project_id, rev } = params;
    return { project_id, rev, offset, len, bytes: game.slice(offset, offset + len) };
  });
  const client = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke,
    subscribeStudioEvents: () => () => {},
  } as StudioClient;
  const reads = () =>
    invoke.mock.calls.filter(([name]) => name === "rom_read_region").map(([, params]) => params);
  return { client, reads };
}

function suggest(
  parts: readonly Part[],
  what_changes = SENTENCE,
  overrides: Partial<ProposalSummary> = {},
): ProposalSummary {
  return {
    id: "prop-1",
    project_id: "proj-1",
    request_id: "req-1",
    expected_revision: 1,
    patch_json: JSON.stringify({
      kind: "byte_patches",
      patches: parts.map(({ offset, bytes }) => ({ offset, bytes })),
      what_changes,
      parts: parts.map(({ name, number = false, can_be_negative = false }) => ({
        name,
        number,
        can_be_negative,
      })),
    }),
    status: "pending",
    reject_reason: null,
    expires_at: 0,
    created_at: 100,
    ...overrides,
  };
}

const WITHOUT_WORDS = JSON.stringify({
  kind: "byte_patches",
  patches: [{ offset: 0x200, bytes: [5] }],
});

function show(proposal: ProposalSummary, studio = makeStudio(), headRev = 1) {
  const links = { openEntity: vi.fn(), openBytes: vi.fn(), openChanges: vi.fn() };
  render(
    <ChatProposalCard
      client={studio.client}
      projectId="proj-1"
      headRev={headRev}
      romSize={GAME_BYTES}
      proposal={proposal}
      schemas={[]}
      links={links}
    />,
  );
  return { studio, links };
}

const lines = () => screen.getAllByRole("listitem").map(({ textContent }) => textContent);
/** The lines in the well that shows what Cartridge read. */
const readings = () =>
  [...document.querySelectorAll(".crt-result li")].map(({ textContent }) => textContent);
const captions = () =>
  [...document.querySelectorAll(".crt-what-sides")].map(({ textContent }) => textContent);
const warning = () => document.querySelector(".crt-proposal-card .crt-slim-alert")?.textContent;
/** What the agent wrote, each on its own, so it can't turn the words around it. */
const isolated = () => [...document.querySelectorAll("bdi")].map(({ textContent }) => textContent);
const linesBecome = (expected: readonly string[]) =>
  waitFor(() => expect(lines()).toEqual(expected));
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });

describe("what a suggestion changes", () => {
  it("reads Now from the game, whatever the agent's sentence claims", async () => {
    const { studio } = show(
      suggest([LIVES], "You start with 5 lives instead of 99."),
      makeStudio({ 512: [3] }),
    );
    expect(
      screen.getByRole("heading", { name: "You start with 5 lives instead of 99." }),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "The agent's description and names. Cartridge can't check them for this game.",
      ),
    ).toBeTruthy();
    await linesBecome(["Lives at the start: now 3 → , after 5"]);
    expect(studio.reads()).toEqual([{ project_id: "proj-1", rev: 1, offset: 0x200, len: 1 }]);
    expect(screen.queryAllByRole("textbox")).toEqual([]);
    expect(screen.queryAllByRole("spinbutton")).toEqual([]);
  });

  it("reads numbers of 1, 2 and 4 bytes, and ones below zero", async () => {
    show(
      suggest([
        { offset: 0x10, bytes: [2], name: "Luck", number: true, can_be_negative: true },
        { offset: 0x12, bytes: [0xfe, 0xff], name: "Speed", number: true, can_be_negative: true },
        { offset: 0x14, bytes: [0x2c, 0x01], name: "Price", number: true },
        { offset: 0x18, bytes: [0xff, 0xff, 0xff, 0xff], name: "Score", number: true },
      ]),
      makeStudio({ 16: [0xfd], 18: [0x04, 0], 20: [0x64, 0], 24: [0, 0, 1, 0] }),
    );
    await linesBecome([
      "Luck: now -3 → , after 2",
      "Speed: now 4 → , after -2",
      "Price: now 100 → , after 300",
      "Score: now 65536 → , after 4294967295",
    ]);
  });

  it("names a part that isn't a number after the numbers, without its bytes", async () => {
    show(suggest([DOOR, LIVES]), makeStudio({ 512: [3] }));
    await linesBecome(["Lives at the start: now 3 → , after 5", "Where the door leads Changes"]);
    expect(screen.getByRole("article").textContent).not.toMatch(/AB|CD|0x/);
  });

  it("keeps what only the agent says apart from what Cartridge read", async () => {
    const claim = { ...DOOR, name: "Coins at the start 10 → 99" };
    show(suggest([claim, LIVES]), makeStudio({ 512: [3] }));
    await waitFor(() => expect(readings()).toEqual(["Lives at the start: now 3 → , after 5"]));
    expect(captions()).toEqual(["From the game: Now → After", "The agent also says:"]);
    // It changes, so it isn't dimmed like a value that stays the same.
    const line = screen.getByText(claim.name).closest(".crt-fact-line");
    expect(line?.hasAttribute("data-changed")).toBe(false);
    expect(line?.querySelector("[data-same]")).toBeNull();
    cleanup();

    show(suggest([claim]));
    expect(lines()).toEqual(["Coins at the start 10 → 99 Changes"]);
    expect(readings()).toEqual([]);
    expect(captions()).toEqual(["The agent says:"]);
  });

  it("keeps the agent's words from turning Cartridge's own around", () => {
    const sentence = "\u{202E}Lives";
    const far = { ...LIVES, name: "\u{202E}Bonus", offset: GAME_BYTES };
    show(suggest([far], sentence));
    expect(warning()).toContain("\u{202E}Bonus is outside the game.");
    expect(isolated()).toEqual([sentence, far.name]);
    cleanup();
    show(suggest([far], sentence, { status: "rejected" }));
    expect(isolated()).toEqual([sentence]);
  });

  it("says so when an older suggestion's words can't be seen", async () => {
    show(suggest([{ ...LIVES, name: "\u{3164}" }], "\u{200B}"));
    expect(
      screen.getByRole("heading", { name: "This suggestion doesn't say what it changes." }),
    ).toBeTruthy();
    await linesBecome(["Unnamed part: now 17 → , after 5"]);
  });

  it("shows what will be saved where two parts overlap", async () => {
    show(suggest([LIVES, { ...LIVES, name: "Lives again", bytes: [7] }]));
    await linesBecome([
      "Lives at the start: now 17 → , after 7",
      "Lives again: now 17 → , after 7",
    ]);
  });

  it("shows markup in the agent's words as text", async () => {
    const markup = '<b>Boss</b><img src="x">';
    show(suggest([{ ...LIVES, name: markup }], markup));
    expect(screen.getByRole("heading", { name: markup })).toBeTruthy();
    await linesBecome([`${markup}: now 17 → , after 5`]);
    expect(document.querySelector("article :is(b, img)")).toBeNull();
  });

  it("says when an older suggestion has no words, and keeps its bytes closed", () => {
    show(suggest([], "", { patch_json: WITHOUT_WORDS }));
    expect(
      screen.getByRole("heading", { name: "This suggestion doesn't say what it changes." }),
    ).toBeTruthy();
    expect(screen.queryByText(/The agent's description/)).toBeNull();
    expect(screen.queryByRole("figure")).toBeNull();
    expect(button("Show bytes").getAttribute("aria-expanded")).toBe("false");
    expect(button("Approve").disabled).toBe(false);
  });

  it("keeps the bytes and their addresses behind a button the keyboard reaches", async () => {
    const { links } = show(suggest([LIVES]));
    expect(screen.queryByRole("figure")).toBeNull();
    expect(screen.queryByRole("button", { name: /View bytes/ })).toBeNull();
    const toggle = button("Show bytes");
    toggle.focus();
    expect(document.activeElement).toBe(toggle);
    // A browser turns Enter or Space on a button into this.
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const after = await screen.findByRole("figure", { name: "After" });
    expect(after.textContent).toBe("After05");
    fireEvent.click(button("View bytes at 0x00000200"));
    expect(links.openBytes).toHaveBeenCalledWith(0x200);
  });

  it("says the numbers aloud once they are read, and no hex", async () => {
    show(suggest([LIVES, DOOR]), makeStudio({ 512: [3] }));
    const said = await screen.findByRole("status");
    await waitFor(() => expect(said.textContent).toBe("Lives at the start: now 3, after 5"));
    expect(screen.getByRole("article", { name: `Suggestion: ${SENTENCE}` })).toBeTruthy();
  });

  it("says where a name ends, so it can't pass for another reading", async () => {
    const parts = [
      { ...LIVES, name: "Coins 10 to 99, Lives" },
      { ...LIVES, name: "Speed", offset: 0x210 },
    ];
    show(suggest(parts), makeStudio({ 512: [3], 528: [4] }));
    const said = await screen.findByRole("status");
    const words = "Coins 10 to 99, Lives: now 3, after 5. Speed: now 4, after 5";
    await waitFor(() => expect(said.textContent).toBe(words));
    cleanup();
    show(suggest(parts, SENTENCE, { status: "committed" }), makeStudio({ 512: [3], 528: [4] }), 2);
    await linesBecome([
      "Coins 10 to 99, Lives: before 3 → , after 5",
      "Speed: before 4 → , after 5",
    ]);
  });

  it("folds parts after the eighth, and reads them only once opened", async () => {
    const parts = Array.from({ length: 10 }, (_, i) => ({
      offset: i * 0x100,
      bytes: [i],
      name: `Level ${i + 1} coins`,
      number: true,
    }));
    const { studio } = show(suggest(parts));
    await waitFor(() => expect(lines()[7]).toBe("Level 8 coins: now 17 → , after 7"));
    expect(lines()).toHaveLength(8);
    const read = () => studio.reads().map(({ offset, len }) => Number(offset) + Number(len));
    expect(Math.max(...read())).toBeLessThanOrEqual(0x800);
    fireEvent.click(button("Show 2 more parts"));
    await waitFor(() => expect(lines()[9]).toBe("Level 10 coins: now 17 → , after 9"));
    fireEvent.click(button("Show fewer parts"));
    expect(lines()).toHaveLength(8);
  });

  it("names what is outside the game in the open part, and can't be approved", async () => {
    show(suggest([LIVES, { ...LIVES, offset: GAME_BYTES, name: "Bonus lives" }]));
    expect(warning()).toContain("Bonus lives is outside the game.");
    expect(button("Approve").disabled).toBe(true);
    await linesBecome(["Lives at the start: now 17 → , after 5", "Bonus lives: Outside the game"]);
    cleanup();

    const far = ["A", "B", "C"].map((name, i) => ({ ...LIVES, name, offset: GAME_BYTES + i }));
    show(suggest(far));
    expect(warning()).toContain("A and 2 more parts are outside the game.");
    cleanup();

    const patch_json = WITHOUT_WORDS.replace("512", String(GAME_BYTES));
    show(suggest([], "", { patch_json }));
    expect(screen.getByText("Part of it is outside the game.")).toBeTruthy();
  });

  it("says in the open part when Now can't be read, and can try again", async () => {
    let broken = true;
    show(
      suggest([LIVES]),
      makeStudio({ 512: [3] }, () => {
        if (broken) throw { code: "INTERNAL", message: "blob a!=b" };
      }),
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(
      "Now can't be read. The saved game file couldn't be opened.",
    );
    expect(lines()).toEqual(["Lives at the start: Set to 5"]);
    broken = false;
    fireEvent.click(button("Try again"));
    await linesBecome(["Lives at the start: now 3 → , after 5"]);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says only what it would set once it is out of date", () => {
    const { studio } = show(suggest([LIVES]), undefined, 2);
    expect(lines()).toEqual(["Lives at the start: Set to 5"]);
    expect(studio.reads()).toEqual([]);
  });

  it("reads Before from the version it was made for once saved", async () => {
    const { studio } = show(
      suggest([LIVES, DOOR], SENTENCE, { status: "committed" }),
      makeStudio({ 512: [3] }),
      2,
    );
    await linesBecome(["Lives at the start: before 3 → , after 5", "Where the door leads Changed"]);
    expect(captions()).toEqual(["From the game: Before → After", "The agent also says:"]);
    expect(studio.reads()[0]?.rev).toBe(1);
  });

  it("is named by its words once it is turned down", () => {
    show(suggest([LIVES], SENTENCE, { status: "rejected" }));
    expect(screen.getByText(SENTENCE).closest("p")?.textContent).toBe(
      `Suggestion rejected: ${SENTENCE}`,
    );
  });

  it.each([
    ["fewer parts than patches", { what_changes: SENTENCE, parts: [] }],
    ["words that aren't text", { what_changes: 5, parts: [{ name: "Lives", number: false }] }],
    ["parts without a sentence", { parts: [{ name: "Lives", number: true }] }],
    ["a number of 3 bytes", { what_changes: SENTENCE, parts: [{ name: "Lives", number: true }] }],
  ])("can't be approved when what it says is damaged: %s", (_, said) => {
    const patches = [{ offset: 0x200, bytes: [1, 2, 3] }];
    show(
      suggest([], "", { patch_json: JSON.stringify({ kind: "byte_patches", patches, ...said }) }),
    );
    expect(screen.getByText("Part of this suggestion can't be read.")).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
    expect(within(screen.getByRole("article")).queryByRole("list")).toBeNull();
  });
});
