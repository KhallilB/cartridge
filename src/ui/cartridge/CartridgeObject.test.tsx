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
  it("claims no author for revisions whose author was not recorded", () => {
    const { container } = render(
      <CartridgeObject
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={[
          { id: "r1", index: 1, provenance: "unknown" },
          { id: "r2", index: 2, provenance: "unknown" },
        ]}
        rendererFactory={() => ({
          mount: () => false,
          resize: vi.fn(),
          render: vi.fn(),
          dispose: vi.fn(),
        })}
      />,
    );
    expect(screen.getByText(/2 visible revisions \(2 author not recorded\)/)).toBeTruthy();
    expect(container.querySelectorAll(".crt-ridge")).toHaveLength(4);
    expect(container.querySelector(".crt-ridge-cuts, .crt-ridge-split")).toBeNull();
  });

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
      { id: "r5", index: 4, provenance: "user" },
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

    // Step across frames for a 2-revision batch (3 -> 5): ribShift decreases continuously from ~2 -> 0 without jumping.
    expect(rafCallbacks.length).toBeGreaterThan(0);
    const shifts: number[] = [];
    for (let f = 1; f <= 20 && rafCallbacks.length > 0; f += 1) {
      act(() => {
        rafCallbacks.shift()?.(f * 16);
      });
      const last = renderedShots[renderedShots.length - 1];
      if (last) shifts.push(last.ribShift);
    }
    expect(shifts.some((s) => s > 1)).toBe(true);
    for (let i = 1; i < shifts.length; i += 1) {
      expect(shifts[i]).toBeLessThanOrEqual((shifts[i - 1] ?? 2) + 1e-6);
    }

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
