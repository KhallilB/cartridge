// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { createSharedCompositor } from "../cast/castShader";
import { DEFAULT_LIGHT_DIR } from "../cast/types";
import { computeSchemePalette } from "../schemes";
import {
  DOCK_MATERIAL,
  type DockUniforms,
  createDockRendererOn,
  resolveDockPaletteRgb,
} from "./dockShader";

function createMockWebGL2Context(overrides?: { compileOk?: boolean; linkOk?: boolean }) {
  const counts = {
    deletedShaders: 0,
    deletedPrograms: 0,
    deletedVaos: 0,
    drawCalls: 0,
  };
  const compileOk = overrides?.compileOk ?? true;
  const linkOk = overrides?.linkOk ?? true;

  const mock = {
    VERTEX_SHADER: 0x8b31,
    FRAGMENT_SHADER: 0x8b30,
    COMPILE_STATUS: 0x8b81,
    LINK_STATUS: 0x8b82,
    TRIANGLES: 0x0004,
    COLOR_BUFFER_BIT: 0x4000,
    createShader: vi.fn(() => ({})),
    shaderSource: vi.fn(),
    compileShader: vi.fn(),
    getShaderParameter: vi.fn(() => compileOk),
    deleteShader: vi.fn(() => {
      counts.deletedShaders += 1;
    }),
    createProgram: vi.fn(() => ({})),
    attachShader: vi.fn(),
    linkProgram: vi.fn(),
    getProgramParameter: vi.fn(() => linkOk),
    deleteProgram: vi.fn(() => {
      counts.deletedPrograms += 1;
    }),
    createVertexArray: vi.fn(() => ({})),
    bindVertexArray: vi.fn(),
    deleteVertexArray: vi.fn(() => {
      counts.deletedVaos += 1;
    }),
    getUniformLocation: vi.fn((_prog: unknown, name: string) => ({ name })),
    useProgram: vi.fn(),
    uniform1f: vi.fn(),
    uniform2f: vi.fn(),
    uniform3f: vi.fn(),
    viewport: vi.fn(),
    clearColor: vi.fn(),
    clear: vi.fn(),
    drawArrays: vi.fn(() => {
      counts.drawCalls += 1;
    }),
  };

  return { gl: mock as unknown as WebGL2RenderingContext, counts };
}

function createTargetCanvas() {
  const canvas = document.createElement("canvas");
  const drawImage = vi.fn();
  const clearRect = vi.fn();
  vi.spyOn(canvas, "getContext").mockImplementation((kind: string) =>
    kind === "2d" ? ({ drawImage, clearRect } as unknown as CanvasRenderingContext2D) : null,
  );
  return { canvas, drawImage, clearRect };
}

function makeDockUniforms(seatProgress: number): DockUniforms {
  const palette = resolveDockPaletteRgb(computeSchemePalette("cobalt"));
  return {
    seatProgress,
    dipProgress: 0.25,
    detailVisibility: 1,
    darkTheme: true,
    lightDir: DEFAULT_LIGHT_DIR,
    leadRgb: palette.lead,
    metalRgb: palette.metal,
  };
}

describe("WebGL2 dock shader renderer", () => {
  it("fails closed to false when WebGL2 context is unavailable", () => {
    const glCanvas = document.createElement("canvas");
    vi.spyOn(glCanvas, "getContext").mockReturnValue(null);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createDockRendererOn(compositor);
    const { canvas } = createTargetCanvas();

    expect(renderer.mount(canvas)).toBe(false);
    expect(compositor.hasMaterial(DOCK_MATERIAL.id)).toBe(true);
  });

  it("renders dock uniforms, handles webglcontextlost, and disposes GL resources cleanly", () => {
    const glCanvas = document.createElement("canvas");
    const { gl, counts } = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockImplementation((kind: string) =>
      kind === "webgl2" ? gl : null,
    );

    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createDockRendererOn(compositor);
    const { canvas, drawImage } = createTargetCanvas();
    const onLost = vi.fn();

    expect(renderer.mount(canvas, onLost)).toBe(true);
    renderer.resize(246, 80, 2);
    expect(canvas.width).toBe(492);
    expect(canvas.height).toBe(160);

    renderer.render(makeDockUniforms(1));
    expect(counts.drawCalls).toBe(1);
    expect(drawImage).toHaveBeenCalledTimes(1);

    // Context loss notifies the caller and pauses draws.
    glCanvas.dispatchEvent(new Event("webglcontextlost"));
    expect(onLost).toHaveBeenCalledTimes(1);
    renderer.render(makeDockUniforms(0));
    expect(counts.drawCalls).toBe(1);

    // Context restoration allows drawing again after remount or next frame.
    glCanvas.dispatchEvent(new Event("webglcontextrestored"));
    renderer.render(makeDockUniforms(0));
    expect(counts.drawCalls).toBe(2);

    renderer.dispose();
    expect(counts.deletedPrograms).toBeGreaterThanOrEqual(1);
    expect(counts.deletedVaos).toBe(1);
  });

  it("includes unseated latches in the dock silhouette before the transparent early return", () => {
    const frag = DOCK_MATERIAL.frag;
    const latchIdx = frag.indexOf("inLatch");
    const earlyReturnIdx = frag.indexOf("if (shape < 0.5)");
    expect(latchIdx).toBeGreaterThan(-1);
    expect(earlyReturnIdx).toBeGreaterThan(latchIdx);
    expect(frag.slice(latchIdx, earlyReturnIdx)).toContain("inLatch");
  });

  it("converts matte stone sRGB constants to linear RGB before lighting and gamma encoding", () => {
    const frag = DOCK_MATERIAL.frag;
    expect(frag).toContain("pow(");
    expect(frag).toContain("vec3(2.2)");
  });

  it("applies the landing dip downward only to the rail while keeping posts and base stationary", () => {
    const frag = DOCK_MATERIAL.frag;
    expect(frag).not.toContain("v_uv.y - dipOffset");
    expect(frag).toContain("float railY = v_uv.y + dipOffset");
  });

  it("mirrors four contacts per side symmetrically around uv.x = 0.5 with a central key gap", () => {
    const frag = DOCK_MATERIAL.frag;
    expect(frag).toContain("float halfX = abs(uv.x - 0.5)");
    expect(frag).toContain("inContactZone");
    expect(frag).not.toContain("uv.x - 0.22");
  });
});
