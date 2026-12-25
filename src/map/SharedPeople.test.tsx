// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { StudioClient } from "../ipc/client";
import type { PreviewRecord, RecordRef } from "../outcome/model";
import { SharedPeople } from "./SharedPeople";

afterEach(cleanup);

const mapRef = (id: string): RecordRef => ({ schema_id: "maps", id });
const person = (id: string, name: string, map: string, x: number, sharedMaps: string[] = []) => {
  const [record, at] = [
    { schema_id: "people", id, fields: {} },
    { x_field: "x", y_field: "y" },
  ];
  const place = { map: mapRef(map), map_name: `Deck ${map}`, x, y: 2, ...at };
  const main = { picture: null, title: { text: name, field: null }, details: [] };
  const maps = { text: "Also changes other maps", records: sharedMaps.map(mapRef) };
  const outcome = { main, members: [], place: { ...place, reach: null, reach_field: null } };
  const shared = sharedMaps.length > 0 && { shared: maps };
  const before = { record, names: {}, limits: {}, outcome, ...shared };
  const rest = { after: before, notes: [], error: null, edits: {} };
  return { schema_id: "people", entity_id: id, before, ...rest } as PreviewRecord;
};

/** Everyone in `listed` changes too, and `picked` is open. */
async function open(picked: PreviewRecord, listed: PreviewRecord[], more: RecordRef[] = []) {
  const asked: { schema_id: string; entity_id: string }[] = [];
  const invokeCommand = async (_name: string, params: Record<string, unknown>) => {
    const edits = params.edits as typeof asked;
    // The runtime's MAX_ENTITY_BATCH_EDITS.
    if (edits.length > 100) throw new Error("Send 1 to 100 edits at a time");
    asked.push(...edits);
    const records = edits.map(({ entity_id }) => listed.find((p) => p.entity_id === entity_id));
    return { project_id: "p1", rev: params.rev, records };
  };
  const onPick = vi.fn();
  const records = [...more, ...listed.map(({ entity_id: id }) => ({ schema_id: "people", id }))];
  const client = { invokeCommand } as unknown as StudioClient;
  const rest = { projectId: "p1", rev: 0, person: picked, onPick };
  render(<SharedPeople client={client} shared={{ text: "", records }} {...rest} />);
  if (listed.length > 0) await waitFor(() => expect(asked).toHaveLength(listed.length));
  const names = () => screen.queryAllByRole("button").map((button) => button.textContent);
  return { names, onPick, asked };
}

it("leaves out whoever is picked, also under the id they have on another map", async () => {
  // Decks 1 and 2 have one list of people, which is named under deck 1.
  const picked = person("2:0", "Porter", "2", 5, ["1"]);
  const { names, onPick } = await open(picked, [
    person("1:0", "Porter", "1", 5),
    person("1:1", "Porter", "1", 6),
    person("1:2", "Stoker", "1", 5),
    person("3:0", "Porter", "3", 5),
    person("2:9", "Cook", "2", 1),
  ]);
  const others = [
    "Porter, Deck 1, 6 across, 2 down",
    "Stoker, Deck 1, 5 across, 2 down",
    "Porter, Deck 3, 5 across, 2 down",
    "Cook, 1 across, 2 down",
  ];
  await waitFor(() => expect(names()).toEqual(others));
  fireEvent.click(screen.getByRole("button", { name: others[0] }));
  expect(onPick).toHaveBeenCalledExactlyOnceWith("1", { schema_id: "people", id: "1:1" });
});

it("tells apart those with one name on one map, also from whoever is picked", async () => {
  const [picked, ...others] = [5, 6, 8].map((x) => person(`1:${x}`, "Porter", "1", x));
  const { names } = await open(picked as PreviewRecord, others);
  await waitFor(() =>
    expect(names()).toEqual(["Porter, 6 across, 2 down", "Porter, 8 across, 2 down"]),
  );
});

it("reads people only, as a map is no one to pick", async () => {
  const more = [mapRef("4"), mapRef("5")];
  const { names, asked } = await open(person("1:0", "Porter", "1", 5), [], more);
  await new Promise((done) => setTimeout(done, 20));
  expect([names(), asked]).toEqual([[], []]);
});

it("links to everyone when more of them change than one request may ask about", async () => {
  const picked = person("1:0", "Porter", "1", 0);
  const others = Array.from({ length: 201 }, (_, i) => person(`1:${i + 1}`, "Porter", "1", i + 1));
  const { names } = await open(picked, others);
  const all = others.map((_, i) => `Porter, ${i + 1} across, 2 down`);
  await waitFor(() => expect(names()).toEqual(all));
});
