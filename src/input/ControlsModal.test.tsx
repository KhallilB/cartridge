// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ControlsModal } from "./ControlsModal";
import { GamepadInputSource, InputManager, KeyboardInputSource } from "./gamepad";
import { createEmptyProfileStore, resolveProfile } from "./profiles";
import type { ProfileStore } from "./types";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeInput(pads: (Gamepad | null)[] = [], onHotkeyDown?: () => void) {
  const store = createEmptyProfileStore();
  return new InputManager({
    keyboard: new KeyboardInputSource(),
    gamepad: new GamepadInputSource({ getGamepads: () => pads }),
    store: { ...store, global: { ...store.global, workbenchHotkeys: { QuickLoad: 1 } } },
    onHotkeyDown,
  });
}

function Harness({
  controllerId = null,
  projectId = "proj-1",
  pads = [],
  onHotkeyDown,
  initial = createEmptyProfileStore(),
}: {
  controllerId?: string | null;
  projectId?: string | null;
  pads?: (Gamepad | null)[];
  onHotkeyDown?: () => void;
  initial?: ProfileStore;
}) {
  const [open, setOpen] = useState(true);
  const [store, setStore] = useState<ProfileStore>(initial);
  const [input] = useState(() => makeInput(pads, onHotkeyDown));

  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Controls
      </button>
      <ControlsModal
        open={open}
        onOpenChange={setOpen}
        input={input}
        store={store}
        controllerId={controllerId}
        projectId={projectId}
        onStoreChange={(next) => {
          input.store = next;
          setStore(next);
        }}
      />
      <output data-testid="resolved-a">
        {resolveProfile(store, controllerId, projectId).keyboard.A}
      </output>
      <output data-testid="resolved-b">
        {resolveProfile(store, controllerId, projectId).keyboard.B}
      </output>
      <output data-testid="resolved-preset">
        {resolveProfile(store, controllerId, projectId).preset}
      </output>
      <output data-testid="resolved-deadzone">
        {resolveProfile(store, controllerId, projectId).deadzone}
      </output>
    </>
  );
}

describe("ControlsModal", () => {
  it("captures keyboard binding, cancels on Escape, and handles conflict swap", () => {
    render(<Harness />);

    const captureA = screen.getByRole("button", { name: "Bind keyboard A" });
    fireEvent.click(captureA);
    expect(screen.getByText(/Press any button or move stick/i)).toBeTruthy();

    fireEvent.keyDown(window, { code: "Escape", key: "Escape" });
    expect(screen.queryByText(/Press any button or move stick/i)).toBeNull();
    expect(screen.getByTestId("resolved-a").textContent).toBe("KeyX");

    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
    fireEvent.keyDown(window, { code: "KeyZ", key: "z" });
    expect(screen.getByRole("alert").textContent).toContain("B");

    fireEvent.click(screen.getByRole("button", { name: "Swap" }));
    expect(screen.getByTestId("resolved-a").textContent).toBe("KeyZ");
    expect(screen.getByTestId("resolved-b").textContent).toBe("KeyX");
  });

  it("shows the other action as unbound after Replace", () => {
    render(<Harness />);
    const keyOf = (action: string) =>
      screen.getByRole("button", { name: `Bind keyboard ${action}` }).textContent;
    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
    fireEvent.keyDown(window, { code: "KeyZ" });
    fireEvent.click(screen.getByRole("button", { name: "Replace" }));
    expect(keyOf("A")).toBe("Z");
    expect(keyOf("B")).toBe("Unbound");
  });

  it("shows what still presses an action whose controller button was taken", () => {
    const base = createEmptyProfileStore();
    const taken = { ...base.global.gamepadButtons, B: null, Up: null };
    render(<Harness initial={{ ...base, global: { ...base.global, gamepadButtons: taken } }} />);
    const padLabel = (action: string) =>
      screen.getByRole("button", { name: `Bind keyboard ${action}` }).nextElementSibling
        ?.textContent;
    expect(padLabel("B")).toBe("Unbound");
    expect(padLabel("Up")).toBe("Axis 1 −");
    expect(padLabel("Down")).toBe("Btn 13");
  });

  it("checks conflicts in the scope being edited", () => {
    render(<Harness />);
    const bindA = (code: string) => {
      fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
      fireEvent.keyDown(window, { code });
    };
    fireEvent.click(screen.getByRole("button", { name: "This Project" }));
    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard B" }));
    fireEvent.keyDown(window, { code: "KeyC" });

    fireEvent.click(screen.getByRole("button", { name: "Global" }));
    bindA("KeyZ");
    expect(screen.getByRole("alert").textContent).toContain("B");
  });

  it("shows the values of the scope being edited, not the ones that override it", () => {
    render(<Harness />);
    const deadzone = () => screen.getByLabelText<HTMLInputElement>(/Analog deadzone/i);
    fireEvent.click(screen.getByRole("button", { name: "This Project" }));
    fireEvent.change(deadzone(), { target: { value: "0.5" } });
    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
    fireEvent.keyDown(window, { code: "KeyC" });

    fireEvent.click(screen.getByRole("button", { name: "Global" }));
    fireEvent.change(deadzone(), { target: { value: "0.2" } });
    expect(deadzone().value).toBe("0.2");
    expect(screen.getByRole("button", { name: "Bind keyboard A" }).textContent).toBe("X");
    expect(screen.getByTestId("resolved-deadzone").textContent).toBe("0.5");
  });

  it("keeps waiting for a key when a shortcut is pressed", () => {
    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
    expect(fireEvent.keyDown(window, { code: "MetaLeft", metaKey: true })).toBe(true);
    fireEvent.keyDown(window, { code: "ControlLeft", ctrlKey: true });
    expect(screen.getByText(/Press any button or move stick/i)).toBeTruthy();
    expect(screen.getByTestId("resolved-a").textContent).toBe("KeyX");
  });

  it("drops a pending conflict when the scope changes", () => {
    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Bind keyboard A" }));
    fireEvent.keyDown(window, { code: "KeyZ" });
    expect(screen.getByRole("alert")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "This Project" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("returns focus to Quick Setup when the wizard closes", () => {
    render(<Harness />);
    const quickSetup = screen.getByRole("button", { name: "Quick Setup" });
    fireEvent.click(quickSetup);
    fireEvent.keyDown(document.activeElement ?? window, { code: "Escape", key: "Escape" });
    expect(screen.queryByText(/Step 1 of 10/i)).toBeNull();
    expect(document.activeElement).toBe(quickSetup);
  });

  it("toggles presets, analog deadzone, scope, and resets to defaults", () => {
    render(<Harness controllerId="Xbox Pad" projectId="proj-1" />);

    fireEvent.click(screen.getByRole("button", { name: "Xbox A/B" }));
    expect(screen.getByTestId("resolved-preset").textContent).toBe("xbox");

    fireEvent.change(screen.getByLabelText(/Analog deadzone/i), { target: { value: "0.55" } });
    expect(screen.getByTestId("resolved-deadzone").textContent).toBe("0.55");

    fireEvent.click(screen.getByRole("button", { name: "This Project" }));
    fireEvent.click(screen.getByRole("button", { name: "Reset to Defaults" }));
    expect(screen.getByTestId("resolved-preset").textContent).toBe("xbox");

    fireEvent.click(screen.getByRole("button", { name: "Global" }));
    fireEvent.click(screen.getByRole("button", { name: "Reset to Defaults" }));
    expect(screen.getByTestId("resolved-preset").textContent).toBe("nintendo");
    expect(screen.getByTestId("resolved-deadzone").textContent).toBe("0.35");
  });

  it("runs Quick Setup Wizard through Up..Select with Skip, Back, and Cancel", () => {
    render(<Harness />);

    fireEvent.click(screen.getByRole("button", { name: "Quick Setup" }));
    expect(screen.getByText(/Step 1 of 10/i)).toBeTruthy();
    expect(screen.getByText("Up")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Skip" }));
    expect(screen.getByText(/Step 2 of 10/i)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(screen.getByText(/Step 1 of 10/i)).toBeTruthy();

    act(() => {
      fireEvent.keyDown(window, { code: "KeyW", key: "w" });
    });
    expect(screen.getByText(/Step 2 of 10/i)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByText(/Step 2 of 10/i)).toBeNull();
  });

  it("leaves no action unbound or doubled when Quick Setup takes a key in use", () => {
    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Quick Setup" }));
    for (let i = 0; i < 4; i += 1) fireEvent.click(screen.getByRole("button", { name: "Skip" }));
    fireEvent.keyDown(window, { code: "KeyZ" });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.getByTestId("resolved-a").textContent).toBe("KeyZ");
    expect(screen.getByTestId("resolved-b").textContent).toBe("KeyX");
  });

  it("highlights pressed buttons in the live button tester", () => {
    const pad = {
      id: "Test Pad",
      index: 0,
      connected: true,
      mapping: "standard",
      timestamp: 0,
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 16 }, (_, i) => ({
        pressed: i === 1,
        touched: i === 1,
        value: i === 1 ? 1 : 0,
      })),
      hapticActuators: [],
      vibrationActuator: null,
    } as unknown as Gamepad;

    const rafCallbacks: FrameRequestCallback[] = [];
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});

    const onHotkeyDown = vi.fn();
    render(<Harness controllerId="Test Pad" pads={[pad]} onHotkeyDown={onHotkeyDown} />);
    const frame = () =>
      act(() => {
        for (const cb of rafCallbacks.splice(0)) cb(16);
      });
    frame();

    const chipA = screen.getByTestId("tester-A");
    expect(chipA.getAttribute("data-pressed")).toBe("true");
    const chipB = screen.getByTestId("tester-B");
    expect(chipB.getAttribute("data-pressed")).toBe("false");
    expect(onHotkeyDown).not.toHaveBeenCalled();

    const dialog = screen.getByRole("dialog");
    fireEvent.keyDown(dialog, { code: "KeyZ", key: "z" });
    frame();
    expect(chipB.getAttribute("data-pressed")).toBe("true");
    fireEvent.keyUp(dialog, { code: "KeyZ", key: "z" });
    frame();
    expect(chipB.getAttribute("data-pressed")).toBe("false");

    fireEvent.keyDown(dialog, { code: "KeyZ", key: "z" });
    fireEvent.blur(window);
    frame();
    expect(chipB.getAttribute("data-pressed")).toBe("false");
  });
});
