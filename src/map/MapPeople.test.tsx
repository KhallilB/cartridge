// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { MapPeople } from "./MapPeople";
import type { MapLook, MapMark } from "./look";

afterEach(cleanup);

it("draws a long list again only when it changes, and still picks by the latest rules", () => {
  const who: MapMark = { kind: "person", name: "BRAM", x: 1, y: 2, leads_to: null, note: null };
  const marks = [who];
  const read = vi.spyOn(marks, "filter");
  const map = { schema_id: "maps", id: "deck" };
  const look: MapLook = { map, name: "Deck", width: 4, height: 4, rows: [], marks };
  const [mapNames, first, second] = [new Map<string, string>(), vi.fn(), vi.fn()];
  const { rerender } = render(<MapPeople look={look} mapNames={mapNames} onPick={first} />);
  const times = read.mock.calls.length;
  rerender(<MapPeople look={look} mapNames={mapNames} onPick={second} />);
  expect(read.mock.calls.length).toBe(times);
  fireEvent.click(screen.getByRole("button", { name: /BRAM/ }));
  expect([first.mock.calls, second.mock.calls]).toEqual([[], [[who]]]);
  rerender(<MapPeople look={{ ...look, marks: [] }} mapNames={mapNames} onPick={second} />);
  expect(screen.getByText("Nobody and nothing to pick.")).toBeTruthy();
});
