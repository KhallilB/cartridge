// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MapCanvas } from "./MapCanvas";
import type { MapMark } from "./look";

afterEach(cleanup);

const IMAGE = { widthPx: 32, heightPx: 32, pixels: new Uint8ClampedArray(32 * 32 * 4) };
const onNothing = () => {};
const mark = (id: string, x: number): MapMark => ({
  kind: "person",
  name: `Person ${id}`,
  x,
  y: x,
  record: { schema_id: "people", id },
  leads_to: null,
  note: null,
});
const MARKS = [mark("1", 0), mark("2", 1)];

describe("MapCanvas keyboard navigation", () => {
  it("cycles marks with arrow keys and clears the pick with Escape", () => {
    const onPick = vi.fn();
    const { rerender } = render(
      <MapCanvas
        name="Deck"
        image={IMAGE}
        marks={MARKS}
        pickedKey={null}
        scale={2}
        onPick={onPick}
        onSquare={() => {}}
      />,
    );

    const canvas = screen.getByLabelText(/Map of Deck, 2 by 2 squares/);
    fireEvent.keyDown(canvas, { key: "ArrowDown" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[0]);

    rerender(
      <MapCanvas
        name="Deck"
        image={IMAGE}
        marks={MARKS}
        pickedKey="people#1"
        scale={2}
        onPick={onPick}
        onSquare={() => {}}
      />,
    );
    fireEvent.keyDown(canvas, { key: "ArrowRight" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[1]);

    rerender(
      <MapCanvas
        name="Deck"
        image={IMAGE}
        marks={MARKS}
        pickedKey="people#2"
        scale={2}
        onPick={onPick}
        onSquare={() => {}}
      />,
    );
    fireEvent.keyDown(canvas, { key: "ArrowUp" });
    expect(onPick).toHaveBeenLastCalledWith(MARKS[0]);

    // Used here, so it must not also stop the agent.
    expect(fireEvent.keyDown(canvas, { key: "Escape" })).toBe(false);
    expect(onPick).toHaveBeenLastCalledWith(null);
  });
});

it("draws whoever is picked last, so nobody else on the square covers the ring", () => {
  const widths: number[] = [];
  const context = {
    lineWidth: 0,
    strokeRect: () => widths.push(context.lineWidth),
    clearRect: () => {},
    setTransform: () => {},
    drawImage: () => {},
    fillRect: () => {},
    putImageData: () => {},
    restore: () => {},
    save: () => {},
  };
  const getContext = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue(context as unknown as null);
  render(
    <MapCanvas
      name="Deck"
      image={IMAGE}
      marks={[mark("1", 0), mark("2", 0), mark("3", 0)]}
      pickedKey="people#1"
      scale={2}
      onPick={() => {}}
      onSquare={() => {}}
    />,
  );
  getContext.mockRestore();
  expect(widths).toEqual([1, 1, 2]);
});

it("paints the art once, however often the map is drawn or zoomed", () => {
  const putImageData = vi.fn();
  const drawImage = vi.fn();
  const context = new Proxy({ putImageData, drawImage } as object, {
    get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    set: () => true,
  });
  vi.stubGlobal("ImageData", class {});
  const getContext = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue(context as unknown as null);
  const view = (scale: number, pickedKey: string | null) => (
    <MapCanvas
      name="Deck"
      image={IMAGE}
      marks={MARKS}
      pickedKey={pickedKey}
      scale={scale}
      onPick={() => {}}
      onSquare={() => {}}
    />
  );
  const { rerender } = render(view(2, null));
  rerender(view(2, "people#1"));
  rerender(view(3, "people#1"));
  getContext.mockRestore();
  vi.unstubAllGlobals();
  expect(drawImage.mock.lastCall?.slice(1)).toEqual([0, 0, 96, 96]);
  expect(drawImage).toHaveBeenCalledTimes(3);
  expect(putImageData).toHaveBeenCalledTimes(1);
});

it("draws the pick again when the project's colour changes", async () => {
  const drawn: unknown[] = [];
  const context = new Proxy({ drawImage: () => drawn.push(1) } as object, {
    get: (known, name) => Reflect.get(known, name) ?? (() => {}),
    set: () => true,
  });
  const getContext = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue(context as unknown as null);
  const view = (scheme: string) => (
    <div data-theme="dark" data-scheme={scheme}>
      <MapCanvas
        {...{ name: "Deck", image: IMAGE, marks: MARKS, pickedKey: "people#1" }}
        scale={2}
        onPick={onNothing}
        onSquare={onNothing}
      />
    </div>
  );
  const { rerender } = render(view("teal"));
  const before = drawn.length;
  rerender(view("amber"));
  await Promise.resolve();
  expect(drawn.length).toBe(before + 1);
  getContext.mockRestore();
});
