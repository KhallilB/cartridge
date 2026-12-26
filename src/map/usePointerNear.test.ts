// @vitest-environment jsdom
import { cleanup, fireEvent, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DRAWER_ID } from "../shell/useWorkspaceLayout";
import { createMapStore } from "./mapStore";
import { usePointerNear } from "./usePointerNear";

const TAP_MS = 350;
const get = (id: string) => document.getElementById(id) as HTMLElement;
const finger = { pointerType: "touch" };

beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = `<div><div id="${DRAWER_ID}"><b id="row"></b><b id="other"></b></div><main id="chat"></main></div>`;
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  document.body.innerHTML = "";
});

function start() {
  const store = createMapStore();
  const hook = renderHook(({ shown }) => usePointerNear(store, shown), {
    initialProps: { shown: true },
  });
  return {
    near: () => store.getSnapshot().near,
    show: (shown: boolean) => hook.rerender({ shown }),
  };
}
// jsdom leaves the fingers out of its own touch events.
const touch = (type: string, at: Element, left: number) =>
  fireEvent(
    at,
    Object.assign(new Event(type, { bubbles: true }), { touches: Array(left).fill(0) }),
  );
const press = (at: Element, down = 1) => {
  fireEvent.pointerDown(at, finger);
  touch("touchstart", at, down);
};
const lift = (at: Element, left = 0) => {
  fireEvent.pointerUp(at, finger);
  fireEvent.pointerOut(at, { ...finger, relatedTarget: null });
  touch("touchend", at, left);
};

it("lets go of a mouse as soon as it is on something else", () => {
  const { near } = start();
  fireEvent.pointerOver(get("row"), { pointerType: "mouse" });
  expect(near()).toBe(true);
  fireEvent.pointerOver(get("chat"), { pointerType: "mouse" });
  expect(near()).toBe(false);
});

describe("usePointerNear, for fingers", () => {
  it("holds until the click of a tap has had its time", () => {
    const { near } = start();
    press(get("row"));
    lift(get("row"));
    vi.advanceTimersByTime(TAP_MS - 1);
    expect(near()).toBe(true);
    vi.advanceTimersByTime(1);
    expect(near()).toBe(false);
  });

  it("holds a finger that scrolled and then rests, until it is lifted", () => {
    const { near } = start();
    press(get("row"));
    fireEvent.pointerCancel(get("row"), finger);
    fireEvent.pointerOut(get("row"), { ...finger, relatedTarget: null });
    touch("touchmove", get("row"), 1);
    vi.advanceTimersByTime(TAP_MS * 10);
    expect(near()).toBe(true);
    // Its pointer is gone, so only the touch ends.
    touch("touchend", get("row"), 0);
    vi.advanceTimersByTime(TAP_MS);
    expect(near()).toBe(false);
  });

  it("starts no timer for a finger that only moves", () => {
    const { near } = start();
    press(get("row"));
    fireEvent.pointerMove(get("row"), finger);
    touch("touchmove", get("row"), 1);
    expect(vi.getTimerCount()).toBe(0);
    expect(near()).toBe(true);
  });

  it.each(["other", "chat"])("holds for one of two fingers when the one on the %s lifts", (id) => {
    const { near } = start();
    press(get("row"));
    press(get(id), 2);
    lift(get(id), 1);
    vi.advanceTimersByTime(TAP_MS * 10);
    expect(near()).toBe(true);
    lift(get("row"));
    vi.advanceTimersByTime(TAP_MS);
    expect(near()).toBe(false);
  });

  it.each(["touchend", "touchcancel"])("lets go after %s on a row that was taken away", (type) => {
    const { near } = start();
    const row = get("row");
    press(row);
    row.remove();
    vi.advanceTimersByTime(TAP_MS * 10);
    expect(near()).toBe(true);
    touch(type, row, 0);
    vi.advanceTimersByTime(TAP_MS);
    expect(near()).toBe(false);
  });

  it("lets go of a finger that was down before the map opened", () => {
    const { near, show } = start();
    show(false);
    press(get("row"));
    show(true);
    fireEvent.pointerMove(get("row"), finger);
    expect(near()).toBe(true);
    lift(get("row"));
    vi.advanceTimersByTime(TAP_MS);
    expect(near()).toBe(false);
  });

  it("listens to nothing once the map is closed", () => {
    const { near, show } = start();
    press(get("row"));
    show(false);
    expect(near()).toBe(false);
    lift(get("row"));
    expect(vi.getTimerCount()).toBe(0);
    fireEvent.pointerOver(get("row"));
    press(get("row"));
    expect(near()).toBe(false);
  });
});
