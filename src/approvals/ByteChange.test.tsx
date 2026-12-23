// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatProposalCard } from "../chat/ChatProposalCard";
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

function show(proposal: ProposalSummary, studio = makeStudio(), headRev = 1) {
  const openBytes = vi.fn();
  render(
    <ChatProposalCard
      client={studio.client}
      projectId="proj-1"
      headRev={headRev}
      proposal={proposal}
      schemas={[]}
      links={{ openEntity: vi.fn(), openBytes, openChanges: vi.fn() }}
    />,
  );
  return { studio, openBytes };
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

describe("ByteChange", () => {
  it("shows bytes now and after for a game Cartridge doesn't know", async () => {
    const { studio } = show(suggest([{ offset: 0x200, bytes: [0x0c, 0x11, 0xff, 0x00, 0x05] }]));
    expect(screen.getByText("Changes 5 bytes in 1 place")).toBeTruthy();
    const at = await place(/^5 bytes, starting 512 bytes into the game/);
    expect(at.getByText("0x00000200")).toBeTruthy();
    await waitFor(() =>
      expect(rows(at.getByRole("figure", { name: "Now" }))).toEqual(["11 11 11 11", "11"]),
    );
    const after = at.getByRole("figure", { name: "After" });
    expect(rows(after)).toEqual(["0C 11 FF 00", "05"]);
    expect(marked(after)).toEqual(["0C", "FF", "00", "05"]);
    expect(screen.getByText("1 byte shown here stays the same.")).toBeTruthy();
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
  });

  it("can't be edited", async () => {
    const { studio } = show(suggest([{ offset: 0x200, bytes: [1, 2] }]));
    await settled();
    expect(screen.queryAllByRole("textbox")).toEqual([]);
    expect(screen.queryAllByRole("spinbutton")).toEqual([]);
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([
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
    const { studio, openBytes } = show(
      suggest([
        { offset: 0x3000, bytes: [9] },
        { offset: 0x202, bytes: [3, 4] },
        { offset: 0x200, bytes: [1, 2] },
        { offset: 0x203, bytes: [7] },
        { offset: 0x210, bytes: [8] },
      ]),
    );
    expect(screen.getByText("Changes 6 bytes in 3 places")).toBeTruthy();
    await settled();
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
    fireEvent.click(button("View bytes"));
    expect(openBytes).toHaveBeenCalledWith(0x200);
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

  it.each([
    ["out of date", {}, 2, "The game changed after this was suggested, so only After is shown."],
    ["expired", { expires_at: 1 }, 1, "This suggestion expired, so only After is shown."],
  ])("shows After alone when it is %s", async (_, overrides, headRev, why) => {
    const { studio } = show(
      suggest([{ offset: 0x200, bytes: [1, 2] }], overrides),
      undefined,
      headRev,
    );
    expect(screen.getByText(why)).toBeTruthy();
    expect(captions()).toEqual(["After"]);
    expect(marked(screen.getByRole("figure"))).toEqual([]);
    expect(studio.sent("rom_read_region")).toEqual([]);
  });

  it.each([
    ["a place outside the game", GAME_BYTES, undefined],
    ["another version's bytes", 0x200, { rev: 2, offset: 0x200, len: 2, bytes: [0x22, 0x22] }],
    ["bytes from elsewhere", 0x200, { rev: 1, offset: 0x100, len: 2, bytes: [0x11, 0x11] }],
    ["too few bytes", 0x200, { rev: 1, offset: 0x200, len: 1, bytes: [0x11] }],
  ])("shows After alone when Now can't be read: %s", async (_, offset, reply) => {
    show(
      suggest([{ offset, bytes: [1, 2] }]),
      makeStudio(() => reply),
    );
    expect(await screen.findByText("Now can't be read, so only After is shown.")).toBeTruthy();
    expect(captions()).toEqual(["After"]);
  });

  it("shows Before from the version a saved suggestion was made from", async () => {
    show(suggest([{ offset: 0x200, bytes: [1] }], { status: "committed" }), undefined, 2);
    await settled();
    expect(captions()).toEqual(["Before", "After"]);
    expect(rows(screen.getByRole("figure", { name: "Before" }))).toEqual(["11"]);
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
