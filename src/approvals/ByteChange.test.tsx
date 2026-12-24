// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatProposalCard, type ChatProposalCardProps } from "../chat/ChatProposalCard";
import type { StudioClient } from "../ipc/client";
import type { ProposalSummary } from "../ipc/types";

afterEach(cleanup);

type Params = Record<string, unknown>;
type Patch = { readonly offset: number; readonly bytes: readonly number[] };

const GAME_BYTES = 0x4000;
const game = (fill: number) => Array.from({ length: GAME_BYTES }, () => fill);
/** Version 1 holds 0x11 everywhere and version 2 holds 0x22, so a mix-up shows. */
const VERSIONS = [game(0x00), game(0x11), game(0x22)];

/** `read` answers instead of the studio when it returns something. */
function makeStudio(read?: (params: Params) => unknown) {
  const invoke = vi.fn<StudioClient["invokeCommand"]>(async (name, params) => {
    if (name === "changes_commit") return { rev: 2 };
    if (name !== "rom_read_region") return {};
    const own = await read?.(params);
    if (own !== undefined) return own;
    const [offset, len] = [Number(params.offset), Number(params.len)];
    if (offset + len > GAME_BYTES) throw { code: "INVALID_PARAMS", message: "outside the ROM" };
    const bytes = VERSIONS[Number(params.rev)]?.slice(offset, offset + len);
    return { project_id: params.project_id, rev: params.rev, offset, len, bytes };
  });
  const client: StudioClient = {
    mode: "tauri",
    listCommands: async () => [],
    invokeCommand: invoke,
    subscribeStudioEvents: () => () => {},
  };
  const sent = (command: string) =>
    invoke.mock.calls.filter(([name]) => name === command).map(([, params]) => params);
  return { client, sent };
}

/** Answers for any place, as a longer game would. */
const readAnything = ({ rev, offset, len }: Params) => ({
  rev,
  offset,
  len,
  bytes: Array(Number(len)).fill(0x11),
});

function suggest(
  patches: readonly Patch[],
  overrides: Partial<ProposalSummary> = {},
): ProposalSummary {
  return {
    id: "prop-1",
    project_id: "proj-1",
    request_id: "req-1",
    expected_revision: 1,
    patch_json: JSON.stringify({ kind: "byte_patches", patches }),
    status: "pending",
    reject_reason: null,
    expires_at: 0,
    created_at: 100,
    ...overrides,
  };
}

function show(
  proposal: ProposalSummary,
  studio = makeStudio(),
  headRev = 1,
  props: Partial<ChatProposalCardProps> = {},
) {
  const openBytes = vi.fn();
  const links = { openEntity: vi.fn(), openBytes, openChanges: vi.fn() };
  const card = (p: ProposalSummary, head: number) => (
    <ChatProposalCard
      client={studio.client}
      projectId="proj-1"
      headRev={head}
      romSize={GAME_BYTES}
      proposal={p}
      schemas={[]}
      links={links}
      {...props}
    />
  );
  const { rerender, unmount } = render(card(proposal, headRev));
  const update = (next: ProposalSummary, head = headRev) => rerender(card(next, head));
  return { studio, openBytes, update, unmount };
}

/** A read that answers only when told to. */
function heldReads() {
  const waiting: (() => void)[] = [];
  const read = () => new Promise<undefined>((done) => waiting.push(() => done(undefined)));
  const answer = (nth: number) => act(async () => waiting[nth]?.());
  return { read, answer };
}

const place = async (name: RegExp) => within(await screen.findByRole("group", { name }));
/** The bytes on one side, by row. */
const rows = (side: HTMLElement) =>
  [...side.querySelectorAll(".crt-byte-row")].map((row) => row.textContent);
const marked = (side: HTMLElement) =>
  [...side.querySelectorAll("mark")].map((byte) => byte.textContent);
const captions = () =>
  screen.getAllByRole("figure").map((side) => side.querySelector("figcaption")?.textContent);
const settled = () =>
  waitFor(() => {
    const sides = screen.getAllByRole("figure");
    expect(sides.filter((side) => side.getAttribute("aria-busy") === "true")).toEqual([]);
  });
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
/** This many places, each too far from the next to be read with it. */
const scattered = (places: number) =>
  Array.from({ length: places }, (_, i) => ({ offset: i * 0x1000, bytes: [1] }));
const FAILED = { code: "INTERNAL", message: "blob a!=b" };

describe("ByteChange", () => {
  it("shows bytes now and after for a game Cartridge doesn't know", async () => {
    const { studio } = show(suggest([{ offset: 0x200, bytes: [0x0c, 0x11, 0xff, 0x00, 0x05] }]));
    expect(screen.getByRole("heading", { name: "Bytes" })).toBeTruthy();
    const at = await place(/^5 bytes, starting 512 bytes into the game/);
    expect(at.getByText("0x00000200")).toBeTruthy();
    await waitFor(() =>
      expect(rows(at.getByRole("figure", { name: "Now" }))).toEqual(["11 11 11 11", "11"]),
    );
    const after = at.getByRole("figure", { name: "After" });
    expect(rows(after)).toEqual(["0C 11 FF 00", "05"]);
    expect(marked(after)).toEqual(["0C", "FF", "00", "05"]);
    expect(studio.sent("rom_read_region")).toEqual([
      { project_id: "proj-1", rev: 1, offset: 0x200, len: 5 },
    ]);
  });

  it("stops at 64 bytes and counts the rest", async () => {
    show(suggest([{ offset: 0, bytes: Array(70).fill(0xab) }]));
    const at = await place(/^70 bytes at the start of the game/);
    await settled();
    for (const name of ["Now", "After"])
      expect(rows(at.getByRole("figure", { name })).join(" ").split(" ")).toHaveLength(64);
    expect(screen.getByText("6 more bytes")).toBeTruthy();
    // The other 6 were never compared.
    expect(screen.getByText("Sets 70 bytes in 1 place")).toBeTruthy();
  });

  it("can't be edited", async () => {
    const { studio } = show(suggest([{ offset: 0x200, bytes: [1, 2] }]));
    await settled();
    expect(screen.queryAllByRole("textbox")).toEqual([]);
    expect(screen.queryAllByRole("spinbutton")).toEqual([]);
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([
      "0x00000200",
      "View bytes",
      "Reject",
      "Approve",
    ]);
    fireEvent.click(button("Approve"));
    await waitFor(() => expect(studio.sent("changes_commit")).toHaveLength(1));
    expect(studio.sent("changes_commit")).toEqual([
      { project_id: "proj-1", proposal_id: "prop-1" },
    ]);
  });

  it("lists each place in order, reads neighbours as one, and lets a later patch win", async () => {
    const { studio } = show(
      suggest([
        { offset: 0x3000, bytes: [9] },
        { offset: 0x202, bytes: [3, 4] },
        { offset: 0x200, bytes: [1, 2] },
        { offset: 0x203, bytes: [7] },
        { offset: 0x210, bytes: [8] },
      ]),
    );
    expect(screen.getByText("Sets 6 bytes in 3 places")).toBeTruthy();
    expect(await screen.findByText("Changes 6 bytes in 3 places")).toBeTruthy();
    expect(screen.getAllByRole("group").map((g) => rows(g))).toEqual([
      ["11 11 11 11", "01 02 03 07"],
      ["11", "08"],
      ["11", "09"],
    ]);
    // Each read loads the whole game, so places near each other share one.
    expect(studio.sent("rom_read_region").map(({ offset, len }) => [offset, len])).toEqual([
      [0x200, 0x11],
      [0x3000, 1],
    ]);
  });

  it("opens the bytes at each place from its address", async () => {
    const { openBytes, update } = show(
      suggest([
        { offset: 0x200, bytes: [1] },
        { offset: 0x300, bytes: [1] },
      ]),
    );
    fireEvent.click(button("View bytes at 0x00000300"));
    expect(openBytes).toHaveBeenLastCalledWith(0x300);
    expect(screen.queryByRole("button", { name: "View bytes" })).toBeNull();

    update(suggest([{ offset: 0x400, bytes: [1] }]));
    fireEvent.click(button("View bytes"));
    expect(openBytes).toHaveBeenLastCalledWith(0x400);
    await settled();
  });

  it("counts only bytes that really change, once it knows what is there", async () => {
    const { read, answer } = heldReads();
    const same = { offset: 0x300, bytes: [0x11] };
    const { update } = show(
      suggest([{ offset: 0x200, bytes: [0x11, 1, 2] }, same]),
      makeStudio(read),
    );
    expect(screen.getByText("Sets 4 bytes in 2 places")).toBeTruthy();
    await answer(0);
    expect(screen.getByText("Changes 2 bytes in 1 place")).toBeTruthy();

    update(suggest([same]));
    await answer(1);
    expect(screen.getByText("Changes nothing")).toBeTruthy();
    expect(screen.queryByText(/^Changes \d|^Sets/)).toBeNull();
  });

  it("says each place in words, and which bytes change", async () => {
    show(
      suggest([
        { offset: 0x200, bytes: [0x0c, 0x11, 0xff, 0x00] },
        { offset: 0x300, bytes: [0x11] },
      ]),
    );
    const words =
      "4 bytes, starting 512 bytes into the game: byte 1 from 11 to 0C, bytes 3 through 4 from 11 11 to FF 00. 1 byte, starting 768 bytes into the game: nothing changes.";
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe(words));
  });

  it("counts 64 bytes across every place, and says which places are left out", async () => {
    show(
      suggest([
        { offset: 0, bytes: Array(60).fill(1) },
        { offset: 0x100, bytes: Array(10).fill(1) },
        { offset: 0x200, bytes: [1, 1] },
        { offset: 0x300, bytes: [1] },
      ]),
    );
    await settled();
    expect(screen.getAllByRole("group")).toHaveLength(2);
    expect(screen.getByText("9 more bytes, including 2 more places")).toBeTruthy();
  });

  it("folds places after the eighth, and reads them only once opened", async () => {
    const { studio } = show(suggest(scattered(10)), makeStudio(readAnything), 1, {
      romSize: 0x10000,
    });
    await settled();
    expect(screen.getAllByRole("group")).toHaveLength(8);
    expect(studio.sent("rom_read_region")).toHaveLength(8);
    expect(screen.getByText("Sets 10 bytes in 10 places")).toBeTruthy();

    fireEvent.click(button("Show 2 more places"));
    expect(await screen.findByText("Changes 10 bytes in 10 places")).toBeTruthy();
    // The first eight aren't said again.
    const said = () => screen.getAllByRole("status").map((s) => s.textContent?.split(". ").length);
    await waitFor(() => expect(said()).toEqual([8, 2]));
    expect(screen.getAllByRole("group")).toHaveLength(10);
    fireEvent.click(button("Show fewer places"));
    expect(screen.getAllByRole("group")).toHaveLength(8);
    fireEvent.click(button("Show 2 more places"));
    await settled();
    expect(studio.sent("rom_read_region")).toHaveLength(10);
  });

  it("says how many of the hidden places it will show", async () => {
    show(suggest(scattered(100)), makeStudio(readAnything), 1, { romSize: 0x100000 });
    fireEvent.click(button("Show 56 of 92 more places"));
    expect(screen.getAllByRole("group")).toHaveLength(64);
    expect(screen.getByText("36 more bytes, including 36 more places")).toBeTruthy();
    fireEvent.click(button("Show fewer places"));
    expect(button("Show 56 of 92 more places")).toBeTruthy();
    await settled();
  });

  it("starts no more reads once it is gone", async () => {
    const { read, answer } = heldReads();
    const { studio, unmount } = show(suggest(scattered(3)), makeStudio(read));
    expect(studio.sent("rom_read_region")).toHaveLength(1);
    await answer(0);
    expect(studio.sent("rom_read_region")).toHaveLength(2);
    unmount();
    await answer(1);
    expect(studio.sent("rom_read_region")).toHaveLength(2);
  });

  it.each([
    ["out of date", {}, 2, /^Out of date: made for/],
    ["expired", { expires_at: 1 }, 1, /^Expired\. Ask/],
  ])("shows After alone when it is %s, and says why once", async (_, overrides, headRev, why) => {
    const { studio } = show(
      suggest([{ offset: 0x200, bytes: [1, 2] }], overrides),
      undefined,
      headRev,
    );
    expect(screen.getAllByText(why, { selector: "span" })).toHaveLength(1);
    expect(screen.queryByText(/only After|The game changed|This suggestion expired/)).toBeNull();
    expect(screen.getByText("Sets 2 bytes in 1 place")).toBeTruthy();
    expect(captions()).toEqual(["After"]);
    expect(marked(screen.getByRole("figure"))).toEqual([]);
    expect(studio.sent("rom_read_region")).toEqual([]);
  });

  it("can't be approved when a place is outside the game, and still shows Now elsewhere", async () => {
    const { studio, openBytes } = show(
      suggest([
        { offset: 0x3ffe, bytes: [1, 2, 3] },
        { offset: 0x3ff0, bytes: [1] },
      ]),
    );
    const outside = await place(/^3 bytes, outside the game/);
    await settled();
    expect(screen.getByText("The place at 0x00003FFE is outside the game.")).toBeTruthy();
    expect(outside.getAllByRole("figure")).toHaveLength(1);
    expect(outside.queryByRole("button")).toBeNull();
    const inside = await place(/^1 byte, starting/);
    expect(rows(inside.getByRole("figure", { name: "Now" }))).toEqual(["11"]);
    expect(button("Approve").disabled).toBe(true);
    expect(openBytes).not.toHaveBeenCalled();
    fireEvent.click(button("Reject"));
    await waitFor(() => expect(studio.sent("changes_reject")).toHaveLength(1));
  });

  it("finds a place outside the game among those it doesn't show", async () => {
    show(
      suggest([
        ...scattered(4),
        { offset: 0x4000, bytes: Array(90).fill(1) },
        { offset: 0x9000, bytes: [1] },
      ]),
    );
    expect(screen.getByText("2 places are outside the game.")).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
    await settled();
  });

  it("says why Now can't be read, and can try again", async () => {
    let broken = true;
    const { studio } = show(
      suggest(scattered(2)),
      makeStudio(({ offset }) => {
        if (broken && offset === 0) throw FAILED;
      }),
    );
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(
      "Now can't be read. The saved game file couldn't be opened.",
    );
    await settled();
    // The other place was read all the same.
    expect(captions()).toEqual(["After", "Now", "After"]);
    expect(button("Approve").disabled).toBe(false);

    broken = false;
    fireEvent.click(button("Try again"));
    expect(document.activeElement).toBe(screen.getByRole("article"));
    await waitFor(() => expect(captions()).toEqual(["Now", "After", "Now", "After"]));
    await settled();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(studio.sent("rom_read_region").map(({ offset }) => offset)).toEqual([0, 0x1000, 0]);
  });

  it.each([
    ["another version's bytes", { rev: 2, offset: 0x200, len: 2, bytes: [0x22, 0x22] }],
    ["bytes from elsewhere", { rev: 1, offset: 0x100, len: 2, bytes: [0x11, 0x11] }],
    ["too few bytes", { rev: 1, offset: 0x200, len: 1, bytes: [0x11] }],
  ])("never shows %s as Now", async (_, reply) => {
    show(
      suggest([{ offset: 0x200, bytes: [1, 2] }]),
      makeStudio(() => reply),
    );
    expect((await screen.findByRole("alert")).textContent).toContain("Now can't be read.");
    expect(captions()).toEqual(["After"]);
  });

  it.each([
    ["suggestion", suggest([{ offset: 0x200, bytes: [1, 2] }]), 1, "11 11"],
    ["version", suggest([{ offset: 0x200, bytes: [1] }], { expected_revision: 2 }), 2, "22"],
  ])("drops a late answer once the %s has changed", async (_, next, headRev, now) => {
    for (const lateFirst of [true, false]) {
      const { read, answer } = heldReads();
      const late = { rev: 1, offset: 0x200, len: 1, bytes: [0xee] };
      const studio = makeStudio(async ({ rev, len }) => {
        await read();
        return rev === 1 && len === 1 ? late : undefined;
      });
      const { update, unmount } = show(suggest([{ offset: 0x200, bytes: [1] }]), studio);
      update(next, headRev);
      const shown = () => rows(screen.getByRole("figure", { name: "Now" }));
      await answer(lateFirst ? 0 : 1);
      expect(shown()).toEqual([lateFirst ? "" : now]);
      await answer(lateFirst ? 1 : 0);
      expect(shown()).toEqual([now]);
      unmount();
    }
  });

  it("shows nothing as Now until the version it moved to has been read", async () => {
    const { read, answer } = heldReads();
    const patches = [{ offset: 0x200, bytes: [1] }];
    const { update } = show(suggest(patches), makeStudio(read));
    await answer(0);
    const shown = () => rows(screen.getByRole("figure", { name: "Now" }));
    expect(shown()).toEqual(["11"]);
    update(suggest(patches, { expected_revision: 2 }), 2);
    expect(shown()).toEqual([""]);
    await answer(1);
    expect(shown()).toEqual(["22"]);
  });

  it("shows Before from the version a saved suggestion was made from", async () => {
    show(suggest([{ offset: 0x200, bytes: [1] }], { status: "committed" }), undefined, 2);
    await settled();
    expect(captions()).toEqual(["Before", "After"]);
    expect(rows(screen.getByRole("figure", { name: "Before" }))).toEqual(["11"]);
  });

  it("still compares a saved suggestion once the game is smaller", async () => {
    const patches = [
      { offset: 0x100, bytes: [1] },
      { offset: 0x300, bytes: [1] },
    ];
    show(suggest(patches, { status: "committed" }), undefined, 2, { romSize: 0x200 });
    const gone = await place(/^1 byte, starting 768 bytes into the game/);
    expect(await screen.findByText("Changes 2 bytes in 2 places")).toBeTruthy();
    expect(rows(gone.getByRole("figure", { name: "Before" }))).toEqual(["11"]);
    expect(screen.queryByText(/outside the game/)).toBeNull();
    expect(screen.getByText(/starting 768 bytes into the game: byte 1 from 11 to 01/)).toBeTruthy();
    // The Bytes panel shows the game as it is now, which no longer has that place.
    expect(gone.queryByRole("button")).toBeNull();
    expect(button("View bytes at 0x00000100")).toBeTruthy();
  });

  it("shows Now when only its record detail is damaged", async () => {
    const patch_json =
      '{"kind":"byte_patches","patches":[{"offset":512,"bytes":[1]}],"edits":[{"id":"7"}]}';
    show(suggest([], { patch_json }));
    await settled();
    expect(captions()).toEqual(["Now", "After"]);
    expect(screen.getByText("Part of this suggestion can't be read.")).toBeTruthy();
    expect(button("Approve").disabled).toBe(true);
  });

  it.each([
    ["a byte over 255", '[{"offset":1,"bytes":[256]}]'],
    ["a byte that isn't a number", '[{"offset":1,"bytes":["1"]}]'],
    ["a place before the start", '[{"offset":-1,"bytes":[1]}]'],
    ["a place too far to count", '[{"offset":9007199254740991,"bytes":[1]}]'],
    ["a patch without bytes", '[{"offset":1,"bytes":[]}]'],
    ["no patches", "[]"],
  ])("can be rejected but not approved when damaged: %s", async (_, patches) => {
    const patch_json = `{"kind":"byte_patches","patches":${patches}}`;
    const { studio } = show(suggest([], { patch_json }));
    expect(screen.getByText("This suggestion can't be read.")).toBeTruthy();
    expect(screen.queryAllByRole("figure")).toEqual([]);
    expect(button("Approve").disabled).toBe(true);
    fireEvent.click(button("Reject"));
    await waitFor(() => expect(studio.sent("changes_reject")).toHaveLength(1));
  });
});
