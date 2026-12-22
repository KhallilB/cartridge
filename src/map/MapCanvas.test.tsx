// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MapCanvas } from "./MapCanvas";
import type { MapEventMarker } from "./mapModel";

afterEach(cleanup);

const IMAGE = { widthPx: 32, heightPx: 32, pixels: new Uint8ClampedArray(32 * 32 * 4) };
const EVENTS: readonly MapEventMarker[] = [
  {
    id: "0:0:0",
    mapId: "0:0",
    localId: 1,
    graphicsId: 1,
    x: 0,
    y: 0,
    trainerType: 0,
    trainerRange: 0,
    scriptPtr: 0,
    scriptOffset: 0,
    linkedTrainerId: null,
    linkedTrainerSchema: null,
  },
  {
    id: "0:0:1",
    mapId: "0:0",
    localId: 2,
    graphicsId: 2,
    x: 1,
    y: 1,
    trainerType: 1,
    trainerRange: 2,
    scriptPtr: 0x08001000,
    scriptOffset: 0x1000,
    linkedTrainerId: "7",
    linkedTrainerSchema: "trainers",
  },
];

describe("MapCanvas keyboard navigation", () => {
  it("cycles events with arrow keys and clears selection with Escape", () => {
    const onSelectEvent = vi.fn();
    const { rerender } = render(
      <MapCanvas
        mapId="0:0"
        image={IMAGE}
        events={EVENTS}
        selectedEventId={null}
        scale={2}
        onSelectEvent={onSelectEvent}
      />,
    );

    const canvas = screen.getByLabelText(/Map 0:0/);
    fireEvent.keyDown(canvas, { key: "ArrowDown" });
    expect(onSelectEvent).toHaveBeenLastCalledWith(EVENTS[0]);

    rerender(
      <MapCanvas
        mapId="0:0"
        image={IMAGE}
        events={EVENTS}
        selectedEventId="0:0:0"
        scale={2}
        onSelectEvent={onSelectEvent}
      />,
    );
    fireEvent.keyDown(canvas, { key: "ArrowRight" });
    expect(onSelectEvent).toHaveBeenLastCalledWith(EVENTS[1]);

    rerender(
      <MapCanvas
        mapId="0:0"
        image={IMAGE}
        events={EVENTS}
        selectedEventId="0:0:1"
        scale={2}
        onSelectEvent={onSelectEvent}
      />,
    );
    fireEvent.keyDown(canvas, { key: "ArrowUp" });
    expect(onSelectEvent).toHaveBeenLastCalledWith(EVENTS[0]);

    // Used here, so it must not also stop the agent.
    expect(fireEvent.keyDown(canvas, { key: "Escape" })).toBe(false);
    expect(onSelectEvent).toHaveBeenLastCalledWith(null);
  });
});
