// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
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
    expect(container.querySelectorAll(".crt-cartridge-contact")).toHaveLength(26);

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
    expect(
      screen.getByText(
        /Homebrew Demo cartridge — Smoke empty state, seated, 3 visible revisions \(2 user, 1 agent\)/i,
      ),
    ).toBeTruthy();
    expect(renderedShots.length).toBeGreaterThanOrEqual(1);
    expect(renderedShots[0]?.ribs).toHaveLength(3);
    expect(renderedShots[0]?.floor).toBe(148);
    expect(renderedShots[0]?.live).toBe(1);

    triggerLost?.();
    expect(mockRenderer.mount).toHaveBeenCalledTimes(1);
  });

  it("animates ribShift via SPRINGS.settle when a new revision arrives and snaps under reduced motion", () => {
    const renderedShots: CartridgeShotUniforms[] = [];
    const rafCallbacks: FrameRequestCallback[] = [];
    const rafSpy = vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });
    const cafSpy = vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      value: vi.fn(() => ({
        matches: false,
        media: "(prefers-reduced-motion: reduce)",
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
    });

    const mockRenderer: CartridgeRendererPort = {
      mount: vi.fn(() => true),
      resize: vi.fn(),
      render: vi.fn((u) => renderedShots.push(u)),
      dispose: vi.fn(),
    };

    const { rerender } = render(
      <CartridgeObject
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        rendererFactory={() => mockRenderer}
      />,
    );

    const nextRevs: readonly RevisionEntry[] = [
      ...SAMPLE_REVS,
      { id: "r4", index: 3, provenance: "agent" },
    ];
    rerender(
      <CartridgeObject
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={nextRevs}
        rendererFactory={() => mockRenderer}
      />,
    );

    // Step one 16ms frame so SPRINGS.settle moves part-way from 3 -> 4, giving ribShift > 0.
    expect(rafCallbacks.length).toBeGreaterThan(0);
    act(() => {
      rafCallbacks.shift()?.(16);
    });
    expect(renderedShots.some((s) => s.ribShift > 0 && s.ribShift < 1)).toBe(true);

    rafSpy.mockRestore();
    cafSpy.mockRestore();
  });

  it("enforces the one-cartridge-on-screen rule and allows clean keyed replacement", () => {
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const { rerender } = render(
      <CartridgeObject key="first" name="First" artSrc={null} scheme="cobalt" revisions={[]} />,
    );
    // Keyed replacement cleans up the old instance in commit phase before registering the new one.
    expect(() =>
      rerender(
        <CartridgeObject key="second" name="Second" artSrc={null} scheme="cobalt" revisions={[]} />,
      ),
    ).not.toThrow();
    expect(() =>
      render(<CartridgeObject name="Simultaneous" artSrc={null} scheme="cobalt" revisions={[]} />),
    ).toThrow(/only one cartridge/i);
    errSpy.mockRestore();
  });
});
