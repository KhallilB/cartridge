// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { GBA_KEY_BITS } from "../../input";
import type { InputOwner } from "../model";
import { PlayController, type PlayControllerProps } from "./PlayController";
import { createControllerMotion } from "./motion";

const { A, B, Right } = GBA_KEY_BITS;
const WIDTH = 400;
const HEIGHT = 181;
// Places in the flat picture, as fractions of its width and height.
const AT = { A: [0.877, 0.553], round: [0.683, 0.467], body: [0.76, 0.72], table: [0.2, 0.9] };

const setup = (props: Partial<PlayControllerProps> = {}) => {
  const motion = props.motion ?? createControllerMotion(props.owner);
  const onKeys = vi.fn();
  const onOwnerChange = vi.fn();
  const element = (owner: InputOwner, agentKeys = 0) => (
    <PlayController
      motion={motion}
      owner={owner}
      agentKeys={agentKeys}
      scheme="cobalt"
      onKeys={onKeys}
      onOwnerChange={onOwnerChange}
      {...props}
    >
      {() => null}
    </PlayController>
  );
  const view = render(element(props.owner ?? "human", props.agentKeys));
  return {
    motion,
    onKeys,
    onOwnerChange,
    show: (o: InputOwner, k = 0) => view.rerender(element(o, k)),
  };
};
const pointer = (type: "pointerDown" | "pointerMove" | "pointerUp", at: readonly number[]) =>
  fireEvent[type](screen.getByTestId("controller-picture"), {
    pointerId: 1,
    clientX: (at[0] ?? 0) * WIDTH,
    clientY: (at[1] ?? 0) * HEIGHT,
  });
const words = () => screen.getByRole("region", { name: "Controller" }).textContent;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, WIDTH, HEIGHT),
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("PlayController", () => {
  it("says who is playing and which buttons are held", () => {
    const { motion, show } = setup();
    expect(words()).toContain("You're playing");
    act(() => motion.holdKeys("human", Right | A));
    expect(words()).toContain("Right + A");

    act(() => motion.holdKeys("human", 0));
    show("agent", B);
    expect(words()).toContain("Agent is playing");
    expect(words()).toContain("B");
  });

  it("keeps a press that takes over, while the old owner is still on screen", () => {
    const { motion } = setup({ owner: "agent" });
    act(() => motion.holdKeys("human", A));
    expect(motion.owner).toBe("human");
    expect(words()).toContain("A");
  });

  it("holds a button long enough for the game to notice a quick tap", () => {
    const { onKeys } = setup();
    pointer("pointerDown", AT.A);
    expect(onKeys).toHaveBeenLastCalledWith(A);
    pointer("pointerUp", AT.A);
    expect(onKeys).toHaveBeenLastCalledWith(A);
    act(() => void vi.advanceTimersByTime(100));
    expect(onKeys).toHaveBeenLastCalledWith(0);
  });

  it("swaps the player from the round key or from the button that says so", () => {
    const { onOwnerChange, show } = setup();
    pointer("pointerDown", AT.round);
    pointer("pointerUp", AT.round);
    expect(onOwnerChange).toHaveBeenLastCalledWith("agent");

    show("agent");
    fireEvent.click(screen.getByRole("button", { name: "Take back" }));
    expect(onOwnerChange).toHaveBeenLastCalledWith("human");
  });

  it("hands over when the controller is dragged across, and not when it is only nudged", () => {
    const { onOwnerChange } = setup();
    const dragBy = (dx: number) => {
      pointer("pointerDown", AT.body);
      for (let i = 1; i <= 10; i++) {
        act(() => void vi.advanceTimersByTime(40));
        pointer("pointerMove", [0.76 + (dx * i) / 10, 0.72]);
      }
      pointer("pointerUp", [0.76 + dx, 0.72]);
    };
    dragBy(-0.05);
    expect(onOwnerChange).not.toHaveBeenCalled();
    dragBy(-0.4);
    expect(onOwnerChange).toHaveBeenCalledWith("agent");
  });

  it("does nothing until a game is loaded", () => {
    const { onKeys, onOwnerChange } = setup({ disabled: true });
    for (const place of [AT.A, AT.round]) {
      pointer("pointerDown", place);
      pointer("pointerUp", place);
    }
    expect(onKeys).not.toHaveBeenCalled();
    expect(onOwnerChange).not.toHaveBeenCalled();
    expect(
      (screen.getByRole("button", { name: "Let agent play" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});
