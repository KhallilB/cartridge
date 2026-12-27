// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAdjustmentStore } from "../approvals/adjustments";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldDescriptor, ProposalSummary } from "../ipc/types";
import type { MapLook, MapMark } from "./look";
import {
  type MapSuggestion,
  inSentences,
  suggestedInWords,
  useMapSuggestions,
} from "./useMapSuggestions";

const u8 = (value: number) => ({ kind: "u8" as const, value });
const person = (id: string, x: number, y: number, more: Partial<MapMark> = {}): MapMark => ({
  kind: "person",
  name: `Person ${id}`,
  x,
  y,
  record: { schema_id: "people", id },
  leads_to: null,
  note: null,
  ...more,
});
const LOOK: MapLook = {
  map: { schema_id: "maps", id: "deck" },
  name: "Deck",
  width: 10,
  height: 10,
  rows: Array(10).fill(".".repeat(10)),
  marks: [
    person("1", 1, 1, { linked: { schema_id: "fights", id: "5" } }),
    person("2", 2, 2, { linked: { schema_id: "fights", id: "5" } }),
    person("3", 3, 3),
  ],
};
const intField = (name: string, isReadOnly = false): FieldDescriptor => ({
  name,
  label: name,
  field_type: { kind: "u8" },
  constraints: { min: 0, max: 9, readonly: isReadOnly },
});
const SCHEMAS: readonly EntitySchema[] = [
  { id: "people", label: "People", fields: ["map", "x", "y"].map((name) => intField(name)) },
];

type Fields = Readonly<Record<string, number>>;
type Edit = readonly [schema: string, id: string, fields: Fields];
const wire = (fields: Fields) =>
  Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, u8(value)]));
/** Waits for an answer. Each takes the version it was made for and its edits. */
const proposal = (id: string, edits: readonly Edit[], more: Partial<ProposalSummary> = {}) => ({
  id,
  project_id: "p1",
  request_id: `req-${id}`,
  expected_revision: 1,
  patch_json: JSON.stringify({
    kind: "byte_patches",
    edits: edits.map(([schema_id, id, fields]) => ({ schema_id, id, changes: wire(fields) })),
    patches: [{ offset: 0, bytes: [0] }],
  }),
  status: "pending" as const,
  reject_reason: null,
  expires_at: 0,
  created_at: 0,
  ...more,
});

/** Where everyone is in the game. Map 0 is the open one, and map 9 is none at all. */
const WORLD: Readonly<Record<string, Fields>> = {
  "1": { map: 0, x: 1, y: 1 },
  "2": { map: 0, x: 2, y: 2 },
  "3": { map: 0, x: 3, y: 3 },
  far: { map: 1, x: 5, y: 5 },
  shared: { map: 1, x: 3, y: 3 },
  "5": { level: 3 },
};
type Asked = { schema_id: string; entity_id: string; fields: Record<string, { value: number }> };
const view = (schema_id: string, id: string, fields: Fields) => {
  const { map = 9, x = 0, y = 0 } = fields;
  const place = {
    map: { schema_id: "maps", id: map === 0 ? "deck" : "hold" },
    map_name: "",
    x,
    y,
    x_field: "x",
    y_field: "y",
    reach: null,
  };
  const picture =
    fields.look === undefined ? null : { set: "looks", id: fields.look, label: "", field: null };
  const others = { text: "Also on Deck", records: [{ schema_id: "maps", id: "deck" }] };
  const main = { picture, title: { text: `Person ${id}`, field: null }, details: [] };
  const outcome = { main, members: [], ...(map !== 9 && { place }) };
  const shared = id === "shared" ? { shared: others } : {};
  const record = { schema_id, id, fields: wire(fields) };
  return { record, names: {}, limits: {}, outcome, ...shared };
};
const answer = ({
  rev,
  project_id,
  edits,
}: { rev: number; project_id: string; edits: Asked[] }) => ({
  project_id,
  rev,
  records: edits.map(({ schema_id, entity_id, fields }) => {
    const before = WORLD[entity_id] ?? {};
    const values = Object.entries(fields).map(([name, { value }]) => [name, value] as const);
    const isRefused = values.some(([, value]) => value > 9);
    const after = { ...before, ...Object.fromEntries(values) };
    return {
      schema_id,
      entity_id,
      before: view(schema_id, entity_id, before),
      after: isRefused ? null : view(schema_id, entity_id, after),
      notes: [],
      error: isRefused ? "Too large" : null,
    };
  }),
});

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());
/** Answers that come only when they are let go, in the order they were asked for. */
function held() {
  const late: (() => void)[] = [];
  const reply = (params: Parameters<typeof answer>[0]) =>
    new Promise((done) => late.push(() => done(answer(params))));
  const come = (i: number) => {
    late[i]?.();
    return pass();
  };
  return { late, reply, come };
}
const pass = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

type Reply = (params: never) => unknown;
/** What it draws, with the edits of every call so far. */
function start(proposals: readonly ProposalSummary[], reply: Reply = answer) {
  const calls: unknown[] = [];
  const client = {
    invokeCommand: async (_name: string, params: { edits: Asked[] }) => {
      calls.push(params.edits.map(({ entity_id, fields }) => [entity_id, fields]));
      return reply(params as never);
    },
  } as unknown as StudioClient;
  const adjustments = createAdjustmentStore();
  const props = {
    client,
    projectId: "p1",
    headRev: 1,
    proposals,
    adjustments,
    schemas: SCHEMAS,
    look: LOOK as MapLook | null,
  };
  const hook = renderHook(useMapSuggestions, { initialProps: props });
  const adjust = (id: string, who: string, fields: Fields) =>
    act(() => adjustments.set(id, () => ({ [`people:${who}`]: wire(fields) })));
  return {
    calls,
    /** Whom each call was about first. */
    asked: () => calls.map((edits) => (edits as string[][])[0]?.[0]),
    adjust,
    adjustments,
    show: (next: Partial<typeof props>) => hook.rerender({ ...props, ...next }),
    stop: hook.unmount,
    reopen: () => renderHook(useMapSuggestions, { initialProps: props }),
    /** Whom it moves from where to where. */
    drawn: () => hook.result.current.map(inShort),
    keys: () => hook.result.current.map(({ key }) => key),
    pictures: () => hook.result.current.map(({ mark }) => mark.picture),
  };
}
const at = (square: MapSuggestion["to"]) => (square ? `${square.x},${square.y}` : "elsewhere");
const inShort = ({ mark, from, to }: MapSuggestion) => `${mark.name}: ${at(from)} to ${at(to)}`;

const ANY = { proposalId: "a", key: "", person: "", isTheirs: true, room: null };

describe("whom a suggestion is about on this map", () => {
  it.each<[string, readonly Edit[], readonly string[]]>([
    ["moves someone", [["people", "1", { x: 4 }]], ["Person 1: 1,1 to 4,1"]],
    ["takes someone to another map", [["people", "1", { map: 1 }]], ["Person 1: 1,1 to elsewhere"]],
    ["brings someone here", [["people", "far", { map: 0 }]], ["Person far: elsewhere to 5,5"]],
    [
      "takes someone out of the game",
      [["people", "1", { map: 9 }]],
      ["Person 1: 1,1 to elsewhere"],
    ],
    ["moves someone on another map", [["people", "far", { x: 2 }]], []],
    [
      "changes several at once",
      [
        ["people", "1", { x: 2, y: 2 }],
        ["people", "2", { x: 1, y: 1 }],
        ["people", "far", { x: 2 }],
      ],
      ["Person 1: 1,1 to 2,2", "Person 2: 2,2 to 1,1"],
    ],
    [
      "changes what is behind two of them",
      [["fights", "5", { level: 8 }]],
      ["Person 1: 1,1 to 1,1", "Person 2: 2,2 to 2,2"],
    ],
    [
      "moves one of those two as well",
      [
        ["fights", "5", { level: 8 }],
        ["people", "2", { x: 7 }],
      ],
      ["Person 2: 2,2 to 7,2", "Person 1: 1,1 to 1,1"],
    ],
    ["changes what is behind nobody here", [["fights", "6", { level: 8 }]], []],
    ["is refused", [["people", "1", { x: 99 }]], []],
  ])("%s", async (_what, edits, drawn) => {
    const hook = start([proposal("a", edits)]);
    await pass();
    expect(hook.drawn()).toEqual(drawn);
  });

  it("leaves out squares this map doesn't have, and shows how they would look", async () => {
    const hook = start([proposal("a", [["people", "1", { x: 7, look: 2 }]])]);
    await pass();
    expect(hook.pictures()).toMatchObject([{ set: "looks", id: 2 }]);
    hook.show({ look: { ...LOOK, width: 5 } });
    expect(hook.drawn()).toEqual(["Person 1: 1,1 to elsewhere"]);
  });

  it("is shown on every map that lists them, on whoever that is there", async () => {
    // Person 3 and the shared one are one entry in the game, under a name for each map.
    const hook = start([proposal("a", [["people", "shared", { x: 6 }]])]);
    await pass();
    expect([hook.drawn(), hook.keys()]).toEqual([["Person 3: 3,3 to 6,3"], ["people#3"]]);
    // Two stand on that square, so it can't be told which.
    const marks = [...LOOK.marks, person("4", 3, 3)];
    hook.show({ look: { ...LOOK, marks } });
    expect(hook.drawn()).toEqual(["Person shared: 3,3 to 6,3"]);
  });

  it("says a count instead of the same again", () => {
    const mark = person("1", 1, 1);
    const all = [mark, { x: 4, y: 1 }, mark, mark].map((to) =>
      suggestedInWords({ ...ANY, from: mark, to, mark }),
    );
    expect(inSentences(all)).toBe(
      "The agent suggests changing them (3 suggestions). The agent suggests moving them to 4 across, 1 down",
    );
  });

  it("says each of those on whoever it is about", () => {
    const mark = person("1", 1, 1);
    const words = (from: MapSuggestion["from"], to: MapSuggestion["to"]) =>
      suggestedInWords({
        proposalId: "a",
        key: "",
        person: "",
        from,
        to,
        mark,
        isTheirs: true,
        room: null,
      });
    expect(words(mark, { x: 4, y: 1 })).toBe("The agent suggests moving them to 4 across, 1 down");
    expect(words(mark, mark)).toBe("The agent suggests changing them");
    expect(words(mark, null)).toBe("The agent suggests taking them off this map");
  });
});

it("leaves out what is answered, too old, expired, staged by you or not about records", async () => {
  const edits: readonly Edit[] = [["people", "1", { x: 4 }]];
  const bytes = JSON.stringify({ kind: "byte_patches", patches: [{ offset: 0, bytes: [0] }] });
  const { calls, drawn } = start([
    proposal("a", edits, { status: "committed" }),
    proposal("b", edits, { expected_revision: 0 }),
    proposal("c", edits, { expires_at: 1 }),
    proposal("d", edits, { request_id: "edit-12-3" }),
    proposal("e", edits, { patch_json: bytes }),
  ]);
  await pass();
  expect([calls, drawn()]).toEqual([[], []]);
});

it("lets each go when its own time comes, and not before", async () => {
  vi.setSystemTime(1_000_000);
  const { drawn } = start([
    proposal("a", [["people", "1", { x: 4 }]], { expires_at: 1010 }),
    proposal("b", [["people", "2", { x: 4 }]], { expires_at: 1020 }),
    proposal("c", [["people", "3", { x: 4 }]]),
  ]);
  await pass(9_999);
  expect(drawn()).toHaveLength(3);
  await pass(1);
  expect(drawn()).toEqual(["Person 2: 2,2 to 4,2", "Person 3: 3,3 to 4,3"]);
  await pass(10_000);
  expect(drawn()).toEqual(["Person 3: 3,3 to 4,3"]);
});

describe("one that expires while the computer sleeps", () => {
  const asleep = async () => {
    vi.setSystemTime(1_000_000);
    const proposals = [proposal("a", [["people", "1", { x: 4 }]], { expires_at: 1010 })];
    const hook = start(proposals);
    await pass();
    expect(hook.drawn()).toHaveLength(1);
    // The clock goes on and the timers don't.
    vi.setSystemTime(90_000_000);
    return { ...hook, again: () => hook.show({ proposals }) };
  };

  it("goes when anything is drawn before its timer goes off", async () => {
    const { again, drawn } = await asleep();
    again();
    expect(drawn()).toEqual([]);
  });

  it("goes within a minute when nothing is", async () => {
    vi.setSystemTime(1_000_000);
    const day = 1000 + 86_400;
    const { drawn } = start([proposal("a", [["people", "1", { x: 4 }]], { expires_at: day })]);
    await pass(200_000);
    expect(drawn()).toHaveLength(1);
    vi.setSystemTime(90_000_000);
    await pass(60_000);
    expect(drawn()).toEqual([]);
  });
});

describe("a suggestion you adjust", () => {
  const move = proposal("a", [["people", "1", { x: 4 }]]);

  it("stands where you put it at once, and is asked about once you stop typing", async () => {
    const { adjust, calls, drawn } = start([move, proposal("b", [["people", "3", { x: 5 }]])]);
    await pass();
    expect(calls).toHaveLength(2);
    for (const x of [5, 6, 7]) adjust("a", "1", { x });
    expect(drawn()[0]).toBe("Person 1: 1,1 to 7,1");
    await pass(79);
    expect(calls).toHaveLength(2);
    await pass(1);
    expect(drawn()[0]).toBe("Person 1: 1,1 to 7,1");
    expect(calls.slice(2)).toEqual([[["1", { x: u8(7) }]]]);
    // Back where it was, it is known.
    adjust("a", "1", {});
    expect(drawn()[0]).toBe("Person 1: 1,1 to 4,1");
    expect(calls).toHaveLength(3);
  });

  it("goes when everything is put back to what the game has", async () => {
    const { adjustments, drawn } = start([move]);
    await pass();
    act(() => adjustments.set("a", () => ({ "people:1": { x: null } })));
    await pass(80);
    expect(drawn()).toEqual([]);
  });

  it("stays where it was while a value is refused, as on its card", async () => {
    const { adjust, drawn } = start([move]);
    await pass();
    adjust("a", "1", { x: 99 });
    await pass(80);
    expect(drawn()).toEqual(["Person 1: 1,1 to 4,1"]);
  });

  it("stands where its card says also when that can't be asked", async () => {
    const { adjust, calls, drawn, show } = start([move], (params: Parameters<typeof answer>[0]) => {
      if (params.edits[0]?.fields.x?.value === 7) throw { code: "INVALID_PARAMS", message: "no" };
      return answer(params);
    });
    await pass();
    adjust("a", "1", { x: 7 });
    await pass(80);
    expect(drawn()).toEqual(["Person 1: 1,1 to 7,1"]);
    // Away from it and back, it is asked again once the project is read again.
    adjust("a", "1", { x: 5 });
    await pass(80);
    adjust("a", "1", { x: 7 });
    await pass(80);
    expect(calls).toHaveLength(3);
    show({ proposals: [move], schemas: [...SCHEMAS] });
    await pass(80);
    expect(calls).toHaveLength(4);
  });

  it("is asked without values that are read only by now", async () => {
    const schemas = [{ ...SCHEMAS[0], fields: [intField("x"), intField("y", true)] }];
    const hook = start([]);
    const old = proposal("a", [["people", "1", { x: 4, y: 7 }]]);
    hook.show({ proposals: [old], schemas: schemas as EntitySchema[] });
    await pass();
    expect(hook.calls).toEqual([[["1", { x: u8(4) }]]]);
  });

  it("drops an answer that comes after a later one", async () => {
    const { reply, come } = held();
    const { adjust, calls, drawn } = start([move], reply);
    await pass();
    await come(0);
    adjust("a", "1", { x: 5 });
    await pass(80);
    adjust("a", "1", { x: 6 });
    // It takes so long that the next is asked first.
    await pass(30_000);
    expect(calls).toHaveLength(3);
    await come(2);
    await come(1);
    expect(drawn()).toEqual(["Person 1: 1,1 to 6,1"]);
    // It is known all the same.
    adjust("a", "1", { x: 5 });
    await pass(80);
    expect([drawn(), calls.length]).toEqual([["Person 1: 1,1 to 5,1"], 3]);
  });

  it("uses an answer to what it is back to, and doesn't ask for it twice", async () => {
    const { reply, come } = held();
    const { adjust, calls, drawn } = start([move], reply);
    await pass();
    adjust("a", "1", { x: 5 });
    await pass(80);
    adjust("a", "1", {});
    await pass(80);
    await come(0);
    expect([drawn(), calls.length]).toEqual([["Person 1: 1,1 to 4,1"], 1]);
  });
});

it("draws again once for answers that come close together, and not once for each", async () => {
  const { reply, come } = held();
  const many = ["1", "2", "3"].map((id) => proposal(id, [["people", id, { x: 8 }]]));
  const hook = start(many, reply);
  await pass();
  await come(0);
  await pass(99);
  await come(1);
  expect(hook.drawn()).toEqual([]);
  // The others may take long.
  await pass(1);
  expect(hook.drawn()).toHaveLength(2);
  await come(2);
  expect(hook.drawn()).toHaveLength(3);
});

it("draws nothing for one that fails, and asks again once the project is read again", async () => {
  let isDown = true;
  const both = [
    proposal("a", [["people", "1", { x: 4 }]]),
    proposal("b", [["people", "2", { x: 4 }]]),
  ];
  const hook = start(both, (params: Parameters<typeof answer>[0]) => {
    if (isDown && params.edits[0]?.entity_id === "1") throw { code: "CODEC", message: "damaged" };
    return answer(params);
  });
  await pass();
  expect(hook.drawn()).toEqual(["Person 2: 2,2 to 4,2"]);
  // What someone types elsewhere is no reason to try again.
  hook.adjust("b", "2", { x: 5 });
  await pass(80);
  expect(hook.calls).toHaveLength(3);
  isDown = false;
  hook.show({ schemas: [...SCHEMAS] });
  await pass(80);
  expect(hook.drawn()).toEqual(["Person 1: 1,1 to 4,1", "Person 2: 2,2 to 5,2"]);
  expect(hook.calls).toHaveLength(4);
});

it.each([
  ["version", { headRev: 2 }, { expected_revision: 2 }],
  ["project", { projectId: "p2" }, { project_id: "p2" }],
])("never uses an answer for another %s", async (_what, next, made) => {
  const { late, reply, come } = held();
  const edits: readonly Edit[] = [["people", "1", { x: 4 }]];
  const hook = start([proposal("a", edits)], reply);
  await pass();
  // Under the same name, as its answer must not be taken for this one's.
  hook.show({ ...next, proposals: [proposal("a", [["people", "1", { x: 6 }]], made)] });
  await pass();
  // Its own waits for that one, so that there is never more than one on its way.
  expect(late).toHaveLength(1);
  await come(0);
  expect([hook.drawn(), late.length]).toEqual([[], 2]);
  await come(1);
  expect(hook.drawn()).toEqual(["Person 1: 1,1 to 6,1"]);
});

describe("which it asks for", () => {
  const all = [
    proposal("a", [["people", "far", { map: 0 }]]),
    proposal("b", [["people", "further", { x: 4 }]]),
    // Nobody here has these behind them, and they stand nowhere.
    proposal("c", [["fights", "6", { level: 8 }]]),
    proposal("d", [["people", "1", { x: 4 }]]),
    proposal("e", [["fights", "5", { level: 8 }]]),
  ];

  it("is one at a time: whom the map has, and then who may come to it", async () => {
    const { reply, come } = held();
    const hook = start(all, reply);
    await pass();
    for (const [i, soFar] of [["1"], ["1", "5"], ["1", "5", "far"]].entries()) {
      expect(hook.asked()).toEqual(soFar);
      await come(i);
    }
    await come(3);
    expect(hook.asked()).toEqual(["1", "5", "far", "further"]);
    expect(hook.drawn()).toContain("Person far: elsewhere to 5,5");
  });

  it("is what you adjust next, also when it wasn't its turn", async () => {
    const { reply, come } = held();
    const hook = start(all, reply);
    await pass();
    hook.adjust("b", "further", { x: 5 });
    await pass(80);
    hook.adjust("d", "1", { x: 5 });
    await pass(80);
    expect(hook.asked()).toEqual(["1"]);
    for (const i of [0, 1, 2, 3, 4, 5]) await come(i);
    expect(hook.asked()).toEqual(["1", "1", "further", "5", "far"]);
  });

  it("is never two at once, whatever changes meanwhile", async () => {
    const { reply, come } = held();
    const hook = start(all, reply);
    await pass();
    hook.show({ look: { ...LOOK } });
    hook.show({ proposals: [...all] });
    hook.adjust("e", "5", {});
    hook.show({ look: null });
    hook.show({ look: { ...LOOK }, schemas: [...SCHEMAS] });
    await pass(1000);
    expect(hook.asked()).toEqual(["1"]);
    await come(0);
    expect(hook.asked()).toEqual(["1", "5"]);
    // Also for the same map, closed and opened again, which asks nothing twice.
    hook.stop();
    const next = hook.reopen();
    await pass(1000);
    expect(hook.asked()).toEqual(["1", "5"]);
    await come(1);
    expect(hook.asked()).toEqual(["1", "5", "far"]);
    next.unmount();
  });

  it("is for the map that is open by then", async () => {
    const { reply, come } = held();
    const hook = start(all, reply);
    await pass();
    const hold = { ...LOOK, map: { schema_id: "maps", id: "hold" }, marks: [person("far", 5, 5)] };
    hook.show({ look: hold });
    await come(0);
    expect(hook.asked()).toEqual(["1", "far"]);
    hook.show({ look: null });
    hook.adjust("d", "1", { x: 6 });
    await come(1);
    await pass(1000);
    expect(hook.asked()).toEqual(["1", "far"]);
  });

  it("goes on after one that isn't answered, whose answer still counts", async () => {
    const { reply, come } = held();
    const hook = start(all, reply);
    await pass(29_999);
    expect(hook.asked()).toEqual(["1"]);
    await pass(1);
    expect(hook.asked()).toEqual(["1", "5"]);
    await come(0);
    await pass(100);
    expect(hook.drawn()).toEqual(["Person 1: 1,1 to 4,1"]);
    // It ends no other's turn, also not for a map that is opened now.
    hook.stop();
    const again = hook.reopen();
    await pass(1000);
    expect(hook.asked()).toEqual(["1", "5"]);
    again.unmount();
  });
});

it("asks and draws only once the map is of the version it is for", async () => {
  const hook = start([proposal("a", [["people", "1", { x: 4 }]])]);
  hook.show({ look: null });
  await pass();
  hook.show({ look: LOOK });
  await pass();
  expect(hook.drawn()).toHaveLength(1);
  expect(hook.calls).toHaveLength(1);
});
