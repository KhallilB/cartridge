// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CartridgeRendererPort } from "../cast/types";
import { CartridgeDock } from "./CartridgeDock";
import { resetActiveCartridgeCountForTests } from "./CartridgeObject";
import type { DockRendererPort, DockUniforms } from "./dockShader";
import type { RevisionEntry } from "./geometry";

afterEach(() => {
  cleanup();
  resetActiveCartridgeCountForTests();
  vi.restoreAllMocks();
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
});
