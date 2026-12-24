// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CartridgeRendererPort, CartridgeShotUniforms } from "../cast/types";
import { useMotionPreference } from "../motionPreference";
import { CartridgeDock } from "./CartridgeDock";
import { resetActiveCartridgeCountForTests } from "./CartridgeObject";
import type { DockRendererPort, DockUniforms } from "./dockShader";
import type { RevisionEntry } from "./geometry";

afterEach(() => {
  cleanup();
  resetActiveCartridgeCountForTests();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.sessionStorage.clear();
  delete document.documentElement.dataset.motion;
});

const SAMPLE_REVS: readonly RevisionEntry[] = [
  { id: "r1", index: 0, provenance: "user" },
  { id: "r2", index: 1, provenance: "agent" },
];

function stubMatchMedia(reducedMotion: boolean) {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: vi.fn((query: string) => ({
      matches: query.includes("prefers-reduced-motion") ? reducedMotion : false,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
}

describe("CartridgeDock", () => {
  it("renders both back and front canonical dock passes sandwiching the cartridge in WebGL2 mode", () => {
    stubMatchMedia(true);
    const dockDraws: DockUniforms[] = [];
    const dockFactory = (): DockRendererPort => ({
      mount: vi.fn(() => true),
      resize: vi.fn(),
      render: vi.fn((u) => dockDraws.push(u)),
      dispose: vi.fn(),
    });
    const cartFactory = (): CartridgeRendererPort => ({
      mount: vi.fn(() => true),
      resize: vi.fn(),
      render: vi.fn(),
      dispose: vi.fn(),
    });

    const { container } = render(
      <CartridgeDock
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        seated={true}
        dockRendererFactory={dockFactory}
        cartridgeRendererFactory={cartFactory}
      />,
    );

    expect(container.querySelector('[data-render-mode="webgl2"]')).toBeTruthy();
    expect(dockDraws.some((d) => d.front === false)).toBe(true);
    expect(dockDraws.some((d) => d.front === true)).toBe(true);
    expect(dockDraws.every((d) => d.seat === 2)).toBe(true);
  });

  it("degrades cleanly to flat mode in jsdom and activates via Enter and Space keys", () => {
    stubMatchMedia(true);
    const onActivate = vi.fn();
    const { container } = render(
      <CartridgeDock
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        seated={false}
        onActivate={onActivate}
      />,
    );

    expect(container.querySelector('[data-render-mode="flat"]')).toBeTruthy();
    const btn = screen.getByRole("button", {
      name: /^Look inside Homebrew Demo.*Latest version not loaded/,
    });
    expect(btn.getAttribute("aria-haspopup")).toBe("dialog");

    fireEvent.keyDown(btn, { key: "Enter" });
    fireEvent.keyDown(btn, { key: " " });
    expect(onActivate).toHaveBeenCalledTimes(2);
  });

  it("snaps directly to seated end state under prefers-reduced-motion: reduce", () => {
    stubMatchMedia(true);
    const { container, rerender } = render(
      <CartridgeDock
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        seated={false}
      />,
    );
    expect(container.querySelector('[data-seated="false"]')).toBeTruthy();

    rerender(
      <CartridgeDock
        name="Homebrew Demo"
        artSrc={null}
        scheme="cobalt"
        revisions={SAMPLE_REVS}
        seated={true}
      />,
    );
    expect(container.querySelector('[data-seated="true"]')).toBeTruthy();
  });

  it.each(["the app's switch", "the system setting"])(
    "settles a cartridge that is already moving when %s turns motion off",
    async (source) => {
      vi.stubGlobal("localStorage", window.sessionStorage);
      const media = Object.assign(new EventTarget(), { matches: false });
      Object.defineProperty(window, "matchMedia", { writable: true, value: () => media });
      const frames: FrameRequestCallback[] = [];
      vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => frames.push(cb));
      vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
        frames[id - 1] = () => {};
      });
      const docks: DockUniforms[] = [];
      const shots: CartridgeShotUniforms[] = [];
      const port = { mount: () => true, resize: () => {}, dispose: () => {} };
      const dockFactory = (): DockRendererPort => ({ ...port, render: (u) => docks.push(u) });
      const cartFactory = (): CartridgeRendererPort => ({ ...port, render: (u) => shots.push(u) });
      function App({ seated, revisions }: { seated: boolean; revisions: typeof SAMPLE_REVS }) {
        const { toggle } = useMotionPreference();
        return (
          <>
            <button type="button" onClick={toggle}>
              Reduce motion
            </button>
            <CartridgeDock
              name="Homebrew Demo"
              artSrc={null}
              scheme="cobalt"
              revisions={revisions}
              seated={seated}
              dockRendererFactory={dockFactory}
              cartridgeRendererFactory={cartFactory}
            />
          </>
        );
      }
      const { rerender } = render(<App seated={false} revisions={SAMPLE_REVS} />);
      const added = [...SAMPLE_REVS, { id: "r3", index: 2, provenance: "user" as const }];
      rerender(<App seated revisions={added} />);
      act(() => {
        for (const frame of frames.splice(0)) frame(16);
      });
      expect(docks.at(-1)?.seat).toBeLessThan(2);
      expect(shots.at(-1)?.ribShift).toBeGreaterThan(0);

      await act(async () => {
        if (source === "the app's switch") {
          fireEvent.click(screen.getByRole("button", { name: "Reduce motion" }));
        } else {
          media.matches = true;
          media.dispatchEvent(new Event("change"));
        }
      });
      expect(docks.at(-1)?.seat).toBe(2);
      expect(shots.at(-1)?.ribShift).toBe(0);
    },
  );
});
