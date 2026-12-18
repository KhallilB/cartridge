// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { computeSchemePalette, schemeToCssVars } from "../schemes";
import { CastSurface } from "./CastSurface";
import {
  type CastMaterialState,
  type CastRendererPort,
  type CastUniforms,
  resolveCastPaletteRgb,
} from "./types";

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

  it("applies the resolved scheme to both CSS fallback variables and WebGL2 uniforms", () => {
    mockReducedMotion(true);
    const fake = createFakeRenderer();
    const pineVars = schemeToCssVars("pine");
    const pineRgb = resolveCastPaletteRgb(computeSchemePalette("pine"));

    const { container, unmount } = render(
      <CastSurface state="filled" scheme="pine" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );
    const el = container.firstElementChild as HTMLElement;
    expect(el.style.getPropertyValue("--crt-lead-body")).toBe(pineVars["--crt-lead-body"]);
    expect(el.style.getPropertyValue("--crt-lead-film")).toBe(pineVars["--crt-lead-film"]);
    expect(el.style.getPropertyValue("--crt-lead-deep")).toBe(pineVars["--crt-lead-deep"]);
    expect(fake.rendered[fake.rendered.length - 1]?.bodyRgb).toEqual(pineRgb.body);
    unmount();

    // When scheme prop is omitted, inherits nearest [data-scheme] ancestor for both paths.
    const fakeInherited = createFakeRenderer();
    const amberVars = schemeToCssVars("amber");
    const amberRgb = resolveCastPaletteRgb(computeSchemePalette("amber"));
    const { container: c2 } = render(
      <div data-scheme="amber">
        <CastSurface state="filled" rendererFactory={() => fakeInherited.port}>
          <span>10</span>
        </CastSurface>
      </div>,
    );
    const inheritedEl = c2.querySelector(".crt-cast-surface") as HTMLElement;
    expect(inheritedEl.style.getPropertyValue("--crt-lead-body")).toBe(
      amberVars["--crt-lead-body"],
    );
    expect(fakeInherited.rendered[fakeInherited.rendered.length - 1]?.bodyRgb).toEqual(
      amberRgb.body,
    );
  });

  it("keeps sweep-capable filled state active while reversing mid-flight back to clear", () => {
    mockReducedMotion(false);
    const rafQueue: FrameRequestCallback[] = [];
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});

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

    let now = 0;
    for (let i = 0; i < 4 && rafQueue.length > 0; i += 1) {
      const next = rafQueue.shift()!;
      now += 16.667;
      act(() => next(now));
    }
    const midFill = fake.rendered[fake.rendered.length - 1]!.fillProgress;
    expect(midFill).toBeGreaterThan(0);
    expect(midFill).toBeLessThan(1);

    // Reverse to clear mid-flight: must stay in sweep-capable "filled" state until fillProgress reaches 0.
    rerender(
      <CastSurface state="clear" rendererFactory={() => fake.port}>
        <span>10</span>
      </CastSurface>,
    );
    const reverseFrame = rafQueue.shift()!;
    now += 16.667;
    act(() => reverseFrame(now));
    const firstReverse = fake.rendered[fake.rendered.length - 1]!;
    expect(firstReverse.state).toBe("filled");
    expect(firstReverse.fillProgress).toBeGreaterThan(0);

    let steps = 0;
    while (rafQueue.length > 0 && steps < 120) {
      const next = rafQueue.shift()!;
      now += 16.667;
      act(() => next(now));
      steps += 1;
    }
    const finalFrame = fake.rendered[fake.rendered.length - 1]!;
    expect(finalFrame.fillProgress).toBe(0);
    expect(finalFrame.state).toBe("clear");
  });
});
