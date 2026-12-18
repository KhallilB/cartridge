// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CastSurface } from "./CastSurface";
import type { CastMaterialState, CastRendererPort, CastUniforms } from "./types";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function createFakeRenderer() {
  const rendered: CastUniforms[] = [];
  let onLost: (() => void) | undefined;
  const dispose = vi.fn();
  const resize = vi.fn();
  const port: CastRendererPort = {
    mount(_canvas, cb) {
      onLost = cb;
      return true;
    },
    render(u) {
      rendered.push(u);
    },
    resize,
    dispose,
  };
  return {
    port,
    rendered,
    dispose,
    resize,
    triggerContextLost() {
      onLost?.();
    },
  };
}

function mockReducedMotion(matches: boolean): void {
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)" ? matches : false,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  });
}

describe("CastSurface", () => {
  it("renders all five material states and automatically downgrades to flat mode in jsdom", () => {
    const states: readonly CastMaterialState[] = ["clear", "filled", "sealed", "raised", "stamped"];
    for (const state of states) {
      const { container, unmount } = render(<CastSurface state={state}>42</CastSurface>);
      const el = container.firstElementChild;
      expect(el?.getAttribute("data-cast-state")).toBe(state);
      expect(el?.getAttribute("data-cast-mode")).toBe("flat");
      unmount();
    }
  });

  it("drives spring transitions via rAF and stops scheduling frames once settled", () => {
    mockReducedMotion(false);
    const rafQueue: FrameRequestCallback[] = [];
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});

    const fake = createFakeRenderer();
    const { container, rerender, unmount } = render(
      <CastSurface state="clear" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );
    expect(container.firstElementChild?.getAttribute("data-cast-mode")).toBe("webgl2");
    expect(rafQueue.length).toBe(0);

    rerender(
      <CastSurface state="filled" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );
    expect(rafQueue.length).toBe(1);

    // Advance 120 frames at 60 Hz; spring must settle and stop scheduling rAF.
    let now = 0;
    let executed = 0;
    while (rafQueue.length > 0 && executed < 120) {
      const next = rafQueue.shift()!;
      now += 16.667;
      act(() => {
        next(now);
      });
      executed += 1;
    }

    expect(executed).toBeGreaterThan(1);
    expect(executed).toBeLessThan(120);
    expect(rafQueue.length).toBe(0);
    expect(fake.rendered[fake.rendered.length - 1]?.fillProgress).toBe(1);

    act(() => {
      fake.triggerContextLost();
    });
    expect(container.firstElementChild?.getAttribute("data-cast-mode")).toBe("flat");

    unmount();
    expect(fake.dispose).toHaveBeenCalledTimes(1);
  });

  it("snaps immediately to end state without scheduling rAF under prefers-reduced-motion", () => {
    mockReducedMotion(true);
    const rafSpy = vi.spyOn(window, "requestAnimationFrame");
    const fake = createFakeRenderer();

    const { rerender } = render(
      <CastSurface state="clear" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );
    rerender(
      <CastSurface state="filled" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );

    expect(rafSpy).not.toHaveBeenCalled();
    const last = fake.rendered[fake.rendered.length - 1];
    expect(last?.fillProgress).toBe(1);
    expect(last?.reducedMotion).toBe(true);
  });
});
