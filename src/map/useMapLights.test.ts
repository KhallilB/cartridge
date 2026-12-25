// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { PreviewRecord } from "../outcome/model";
import { createMapStore } from "./mapStore";
import { useMapLights } from "./useMapLights";

afterEach(cleanup);

/** Someone whose sight is held by `eyes`, if they have that value. */
const answer = (...names: string[]) =>
  ({
    schema_id: "crew",
    entity_id: "7",
    before: {
      record: { fields: Object.fromEntries(names.map((name) => [name, { kind: "u8", value: 1 }])) },
      outcome: {
        main: { picture: null },
        members: [],
        place: { x_field: "col", y_field: "line", reach_field: "eyes" },
      },
    },
    after: null,
  }) as unknown as PreviewRecord;
function lights() {
  const store = createMapStore();
  const { result, ...hook } = renderHook((of: PreviewRecord) => useMapLights(store, of), {
    initialProps: answer("col", "line", "eyes", "wage"),
  });
  const lit = () => store.getSnapshot().lit;
  return { ...hook, store, lit, now: () => result.current };
}

it("lights what is pointed at and what has focus, until each is left", () => {
  const { lit, now } = lights();
  act(() => now().onFocus("eyes"));
  act(() => now().onHover("line"));
  expect(lit()).toEqual(["place", "sight"]);
  act(() => now().onHover("wage"));
  expect(lit()).toEqual(["sight"]);
  act(() => now().onFocus(null));
  expect(lit()).toEqual([]);
});

it("goes out when the value goes, and when the editor closes", () => {
  const { lit, now, rerender, unmount } = lights();
  act(() => now().onHover("eyes"));
  expect(lit()).toEqual(["sight"]);
  rerender(answer("col", "line"));
  expect(lit()).toEqual([]);
  rerender(answer("eyes"));
  act(() => now().onHover("eyes"));
  expect(lit()).toEqual(["sight"]);
  unmount();
  expect(lit()).toEqual([]);
});

it("has the values stand out that the map shows, while they are pointed at there", () => {
  const { store, now } = lights();
  act(() => store.dispatch({ type: "pointAt", on: true }));
  expect(["col", "line", "eyes", "wage"].filter(now().has)).toEqual(["col", "line", "eyes"]);
  // Nothing glides, and nothing is lit in return.
  expect([now().at, store.getSnapshot().lit]).toEqual([null, []]);
  act(() => store.dispatch({ type: "pointAt", on: false }));
  expect(now().has("eyes")).toBe(false);
});
