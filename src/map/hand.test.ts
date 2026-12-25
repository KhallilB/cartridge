// @vitest-environment jsdom
import { expect, it, vi } from "vitest";
import { watchHand } from "./hand";

function open(takes = true) {
  const box = document.createElement("div");
  const hand = { takes: vi.fn(() => takes), pan: vi.fn(), pinch: vi.fn(), letGo: vi.fn() };
  const stop = watchHand(box, hand);
  /** Whether the event was kept from the panel behind. */
  const send = (type: string, more: object) => {
    const event = type === "wheel" ? new WheelEvent(type, { cancelable: true, ...more }) : null;
    const sent = event ?? new Event(type, { cancelable: true });
    // jsdom drops the pointer and the keys from a wheel event.
    for (const [key, value] of Object.entries({ clientX: 7, clientY: 9, ...more }))
      Object.defineProperty(sent, key, { value });
    box.dispatchEvent(sent);
    return sent.defaultPrevented;
  };
  return { hand, stop, send };
}

it("pans with the wheel, or leaves it to the panel when the map doesn't take it", () => {
  const map = open();
  expect(map.send("wheel", { deltaX: 5, deltaY: 30 })).toBe(true);
  expect(map.hand.takes).toHaveBeenCalledWith(5, 30);
  expect(map.hand.pan).toHaveBeenCalledWith(5, 30);
  const still = open(false);
  expect(still.send("wheel", { deltaY: 30 })).toBe(false);
  expect(still.hand.pan).not.toHaveBeenCalled();
  // A pinch zooms the whole page if it isn't taken.
  expect(still.send("wheel", { deltaY: 30, ctrlKey: true })).toBe(true);
  expect(still.hand.pinch).toHaveBeenCalledWith(expect.any(Number), 7, 9, false);
});

it("reads a WebKit pinch step by step, and starts afresh with the next one", () => {
  const { hand, send } = open();
  expect(send("gesturestart", { scale: 1 })).toBe(true);
  expect(send("gesturechange", { scale: 1.5 })).toBe(true);
  expect(send("gesturechange", { scale: 3 })).toBe(true);
  expect(hand.pinch.mock.calls).toEqual([
    [1.5, 7, 9, true],
    [2, 7, 9, true],
  ]);
  expect(hand.letGo).toHaveBeenCalledTimes(1);
  expect(send("gestureend", { scale: 3 })).toBe(true);
  expect(hand.letGo).toHaveBeenCalledTimes(2);
  send("gesturechange", { scale: 1.2 });
  expect(hand.pinch).toHaveBeenLastCalledWith(1.2, 7, 9, true);
});

it("lets go when the window loses focus, and hears nothing once stopped", () => {
  const { hand, send, stop } = open();
  window.dispatchEvent(new Event("blur"));
  expect(hand.letGo).toHaveBeenCalledTimes(1);
  stop();
  window.dispatchEvent(new Event("blur"));
  for (const type of ["wheel", "gesturestart", "gesturechange", "gestureend"])
    expect(send(type, { deltaY: 9, scale: 2 }), type).toBe(false);
  expect(hand.letGo).toHaveBeenCalledTimes(1);
  expect(hand.pan).not.toHaveBeenCalled();
  expect(hand.pinch).not.toHaveBeenCalled();
});
