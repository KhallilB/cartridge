// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler, createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  GamepadInputSource,
  InputManager,
  KeyboardInputSource,
  createEmptyProfileStore,
} from "../input";
import { EmulatorStage, type EmulatorStageProps } from "./EmulatorStage";
import { FRAME_RGBA_BYTES } from "./model";

const FRAME_MS = 16;
const putImageData = vi.fn();
const onRender = vi.fn();
const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
const game = () => screen.getByRole("application", { name: /Game screen/ });
const accept = () => vi.fn(async (_mask: number) => true);
const frameOf = (bytes = FRAME_RGBA_BYTES) => vi.fn(async () => new ArrayBuffer(bytes));

function stage(props: Partial<EmulatorStageProps> = {}) {
  return (
    <Profiler id="stage" onRender={onRender}>
      <EmulatorStage
        gameRef={createRef()}
        canvasRef={canvasRef}
        running={true}
        pausedFrame={null}
        fetchFrame={frameOf()}
        onKeys={accept()}
        onPicture={vi.fn()}
        {...props}
      />
    </Profiler>
  );
}
let canvasRef = createRef<HTMLCanvasElement>();

beforeEach(() => {
  vi.useFakeTimers();
  canvasRef = createRef();
  vi.stubGlobal(
    "ImageData",
    class {
      constructor(
        readonly data: Uint8ClampedArray,
        readonly width: number,
        readonly height: number,
      ) {}
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ putImageData } as never);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  putImageData.mockReset();
  onRender.mockReset();
});

describe("EmulatorStage", () => {
  it("paints one 240x160 frame per display frame without re-rendering React", async () => {
    render(stage());
    await advance(FRAME_MS * 2);
    putImageData.mockClear();
    onRender.mockClear();
    await advance(FRAME_MS * 60);

    expect(putImageData.mock.calls.length).toBeGreaterThanOrEqual(59);
    expect(putImageData.mock.calls.length).toBeLessThanOrEqual(61);
    expect(putImageData.mock.calls[0]?.[0]).toMatchObject({ width: 240, height: 160 });
    expect(onRender).not.toHaveBeenCalled();
  });

  it("refuses a frame of the wrong size, says so, and recovers", async () => {
    const fetchFrame = frameOf();
    fetchFrame.mockResolvedValueOnce(new ArrayBuffer(16));
    render(stage({ fetchFrame }));
    await advance(FRAME_MS);
    expect(putImageData).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain("16 bytes");
    await advance(600);
    expect(putImageData).toHaveBeenCalled();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("repaints only for a new frame while paused", async () => {
    const props = { running: false, fetchFrame: frameOf(), onPicture: vi.fn(), onKeys: accept() };
    const view = render(stage({ ...props, pausedFrame: 1 }));
    await advance(1000);
    expect(props.fetchFrame).toHaveBeenCalledTimes(1);
    view.rerender(stage({ ...props, pausedFrame: 2 }));
    await advance(1000);
    expect(props.fetchFrame).toHaveBeenCalledTimes(2);
  });

  it("holds GBA buttons while keys are down and releases them on blur or a shortcut", () => {
    const onKeys = accept();
    render(stage({ onKeys }));
    fireEvent.keyDown(game(), { code: "KeyX" });
    fireEvent.keyDown(game(), { code: "KeyX", repeat: true });
    fireEvent.keyDown(game(), { code: "ArrowUp" });
    fireEvent.keyUp(game(), { code: "KeyX" });
    fireEvent.blur(game());
    expect(onKeys.mock.calls.flat()).toEqual([1, 65, 64, 0]);

    // macOS sends no keyup for keys released while Cmd is down.
    onKeys.mockClear();
    fireEvent.keyDown(game(), { code: "ArrowUp" });
    fireEvent.keyDown(game(), { code: "MetaLeft", metaKey: true });
    expect(onKeys.mock.calls.flat()).toEqual([64, 0]);
    expect(fireEvent.keyDown(game(), { code: "Tab" })).toBe(true);
  });

  it("releases held buttons when the window loses focus but the game keeps it", () => {
    const onKeys = accept();
    render(stage({ onKeys }));
    game().focus();
    fireEvent.keyDown(game(), { code: "KeyX" });
    fireEvent(window, new Event("blur"));
    expect(document.activeElement).toBe(game());
    expect(onKeys.mock.calls.flat()).toEqual([1, 0]);
  });

  it("releases held buttons when it unmounts", () => {
    const onKeys = accept();
    render(stage({ onKeys }));
    fireEvent.keyDown(game(), { code: "KeyX" });
    cleanup();
    expect(onKeys.mock.calls.flat()).toEqual([1, 0]);
  });

  it("sends a release again when the emulator did not take the first one", async () => {
    const onKeys = accept();
    render(stage({ onKeys }));
    fireEvent.keyDown(game(), { code: "KeyX" });
    onKeys.mockResolvedValueOnce(false);
    fireEvent.keyUp(game(), { code: "KeyX" });
    await advance(0);
    fireEvent.blur(game());
    expect(onKeys.mock.calls.flat()).toEqual([1, 0, 0]);
  });

  it("polls InputManager gamepads on the frame tick without re-rendering React", async () => {
    const buttons = Array.from({ length: 16 }, (_, i) => ({
      pressed: i === 1,
      touched: i === 1,
      value: i === 1 ? 1 : 0,
    }));
    let pads: (Gamepad | null)[] = [
      {
        id: "Pad",
        index: 0,
        connected: true,
        mapping: "standard",
        timestamp: 0,
        axes: [0, 0, 0, 0],
        buttons,
        hapticActuators: [],
        vibrationActuator: null,
      } as unknown as Gamepad,
    ];
    const input = new InputManager({
      keyboard: new KeyboardInputSource(),
      gamepad: new GamepadInputSource({ getGamepads: () => pads }),
      store: createEmptyProfileStore(),
    });
    const onKeys = accept();
    render(stage({ onKeys, input, projectId: "p1" }));
    await advance(FRAME_MS * 2);
    onRender.mockClear();

    fireEvent.keyDown(game(), { code: "ArrowUp" });
    await advance(FRAME_MS * 2);
    expect(onRender).not.toHaveBeenCalled();
    expect(onKeys).toHaveBeenCalledWith(1 | 64);

    pads = [null];
    fireEvent(window, new Event("gamepaddisconnected"));
    await advance(FRAME_MS);
    expect(onKeys).toHaveBeenLastCalledWith(64);
    input.dispose();
  });

  it("keeps polling controller hotkeys while paused", async () => {
    const buttons = Array.from({ length: 16 }, (_, i) => ({
      pressed: i === 6,
      touched: i === 6,
      value: i === 6 ? 1 : 0,
    }));
    const pads: (Gamepad | null)[] = [
      {
        id: "Pad",
        index: 0,
        connected: true,
        mapping: "standard",
        timestamp: 0,
        axes: [0, 0, 0, 0],
        buttons,
        hapticActuators: [],
        vibrationActuator: null,
      } as unknown as Gamepad,
    ];
    const onHotkeyDown = vi.fn();
    const store = createEmptyProfileStore();
    const input = new InputManager({
      keyboard: new KeyboardInputSource(),
      gamepad: new GamepadInputSource({ getGamepads: () => pads }),
      store: {
        ...store,
        global: { ...store.global, workbenchHotkeys: { Pause: 6 } },
      },
      onHotkeyDown,
    });
    render(stage({ running: false, input, projectId: "p1" }));
    await advance(FRAME_MS * 2);
    expect(onHotkeyDown).toHaveBeenCalledWith("Pause");
    input.dispose();
  });

  it("sends a zero mask on unmount even when a controller button is still held", async () => {
    const buttons = Array.from({ length: 16 }, (_, i) => ({
      pressed: i === 1,
      touched: i === 1,
      value: i === 1 ? 1 : 0,
    }));
    const pads: (Gamepad | null)[] = [
      {
        id: "Pad",
        index: 0,
        connected: true,
        mapping: "standard",
        timestamp: 0,
        axes: [0, 0, 0, 0],
        buttons,
        hapticActuators: [],
        vibrationActuator: null,
      } as unknown as Gamepad,
    ];
    const input = new InputManager({
      keyboard: new KeyboardInputSource(),
      gamepad: new GamepadInputSource({ getGamepads: () => pads }),
      store: createEmptyProfileStore(),
    });
    const onKeys = accept();
    render(stage({ onKeys, input, projectId: "p1" }));
    await advance(FRAME_MS * 2);
    expect(onKeys).toHaveBeenCalledWith(1);
    cleanup();
    expect(onKeys).toHaveBeenLastCalledWith(0);
    input.dispose();
  });

  it("suspends controller polling while the window is unfocused and resumes on focus", async () => {
    const buttons = Array.from({ length: 16 }, (_, i) => ({
      pressed: i === 1,
      touched: i === 1,
      value: i === 1 ? 1 : 0,
    }));
    const pads: (Gamepad | null)[] = [
      {
        id: "Pad",
        index: 0,
        connected: true,
        mapping: "standard",
        timestamp: 0,
        axes: [0, 0, 0, 0],
        buttons,
        hapticActuators: [],
        vibrationActuator: null,
      } as unknown as Gamepad,
    ];
    const input = new InputManager({
      keyboard: new KeyboardInputSource(),
      gamepad: new GamepadInputSource({ getGamepads: () => pads }),
      store: createEmptyProfileStore(),
    });
    const onKeys = accept();
    render(stage({ onKeys, input, projectId: "p1" }));
    await advance(FRAME_MS * 2);
    expect(onKeys).toHaveBeenLastCalledWith(1);

    fireEvent(window, new Event("blur"));
    expect(onKeys).toHaveBeenLastCalledWith(0);
    onKeys.mockClear();
    await advance(FRAME_MS * 3);
    expect(onKeys).not.toHaveBeenCalled();

    fireEvent(window, new Event("focus"));
    await advance(FRAME_MS * 2);
    expect(onKeys).toHaveBeenLastCalledWith(1);
    input.dispose();
  });

  it("releases active controller hotkeys on blur and unmount", async () => {
    const buttons = Array.from({ length: 16 }, (_, i) => ({
      pressed: i === 6,
      touched: i === 6,
      value: i === 6 ? 1 : 0,
    }));
    const pads: (Gamepad | null)[] = [
      {
        id: "Pad",
        index: 0,
        connected: true,
        mapping: "standard",
        timestamp: 0,
        axes: [0, 0, 0, 0],
        buttons,
        hapticActuators: [],
        vibrationActuator: null,
      } as unknown as Gamepad,
    ];
    const onHotkeyDown = vi.fn();
    const onHotkeyUp = vi.fn();
    const store = createEmptyProfileStore();
    const input = new InputManager({
      keyboard: new KeyboardInputSource(),
      gamepad: new GamepadInputSource({ getGamepads: () => pads }),
      store: { ...store, global: { ...store.global, workbenchHotkeys: { FastForward: 6 } } },
      onHotkeyDown,
      onHotkeyUp,
    });
    render(stage({ input, projectId: "p1" }));
    await advance(FRAME_MS * 2);
    expect(onHotkeyDown).toHaveBeenCalledWith("FastForward");

    fireEvent(window, new Event("blur"));
    expect(onHotkeyUp).toHaveBeenCalledWith("FastForward");

    onHotkeyDown.mockClear();
    onHotkeyUp.mockClear();
    fireEvent(window, new Event("focus"));
    await advance(FRAME_MS * 2);
    expect(onHotkeyDown).toHaveBeenCalledWith("FastForward");
    cleanup();
    expect(onHotkeyUp).toHaveBeenCalledWith("FastForward");
    input.dispose();
  });
});
