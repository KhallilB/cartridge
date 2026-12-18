// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CartridgeRendererPort, CartridgeShotUniforms } from "../cast/types";
import { CartridgeObject, resetActiveCartridgeCountForTests } from "./CartridgeObject";
import { CoreSample } from "./CoreSample";
import { type RevisionEntry, computeCoreSampleRidges } from "./geometry";

afterEach(() => {
  cleanup();
  resetActiveCartridgeCountForTests();
});

const SAMPLE_REVS: readonly RevisionEntry[] = [
  { id: "r1", index: 0, provenance: "user" },
  { id: "r2", index: 1, provenance: "agent" },
  { id: "r3", index: 2, provenance: "user" },
];

describe("CoreSample", () => {
  it("renders symmetric non-pressable ridges with non-color provenance cues and aria summary", () => {
    const ridges = computeCoreSampleRidges(SAMPLE_REVS, "cobalt");
    const { container } = render(<CoreSample side="left" ridges={ridges} showFineDetail />);
    const group = screen.getByRole("group", { name: /3 revisions/i });
    expect(group).toBeTruthy();
    expect(container.querySelectorAll("button")).toHaveLength(0);
    expect(container.querySelectorAll('[data-provenance="user"]')).toHaveLength(2);
    expect(container.querySelectorAll('[data-provenance="agent"]')).toHaveLength(1);
  });
});

describe("CartridgeObject", () => {
  it("renders Smoke empty state when artSrc is null and local art when provided", () => {
    const { rerender, container } = render(
      <CartridgeObject
        name="Empty Project"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
      />,
    );
    expect(container.querySelector('[data-scheme="smoke"]')).toBeTruthy();
    expect(screen.getByText(/no art loaded/i)).toBeTruthy();

    rerender(
      <CartridgeObject
        name="Homebrew Demo"
        artSrc="data:image/png;base64,iVBORw0KGgo="
        scheme="cobalt"
        revisions={SAMPLE_REVS}
      />,
    );
    expect(container.querySelector('[data-scheme="cobalt"]')).toBeTruthy();
    expect(container.querySelector("img")?.getAttribute("src")).toContain("data:image/png");
  });

  it("renders via canonical WebGL2 JC cartridge shader when available and falls back cleanly on context loss", () => {
    const renderedShots: CartridgeShotUniforms[] = [];
    let triggerLost: (() => void) | undefined;
    const mockRenderer: CartridgeRendererPort = {
      mount: vi.fn((_c, onLost) => {
        triggerLost = onLost;
        return true;
      }),
      resize: vi.fn(),
      render: vi.fn((u) => {
        renderedShots.push(u);
      }),
      dispose: vi.fn(),
    };

    const { container } = render(
      <CartridgeObject
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        seated={true}
        floorPx={148}
        rendererFactory={() => mockRenderer}
      />,
    );

    expect(container.querySelector('[data-render-mode="webgl2"]')).toBeTruthy();
    expect(renderedShots.length).toBeGreaterThanOrEqual(1);
    expect(renderedShots[0]?.ribs).toHaveLength(3);
    expect(renderedShots[0]?.floor).toBe(148);
    expect(renderedShots[0]?.live).toBe(1);

    triggerLost?.();
    expect(mockRenderer.mount).toHaveBeenCalledTimes(1);
  });

  it("enforces the one-cartridge-on-screen rule by throwing when a second instance mounts", () => {
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    render(<CartridgeObject name="First" artSrc={null} scheme="cobalt" revisions={[]} />);
    expect(() =>
      render(<CartridgeObject name="Second" artSrc={null} scheme="cobalt" revisions={[]} />),
    ).toThrow(/only one cartridge/i);
    errSpy.mockRestore();
  });
});
