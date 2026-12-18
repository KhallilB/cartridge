// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { createSharedCompositor } from "../cast/castShader";
import { computeSchemePalette } from "../schemes";
import {
  DOCK_MATERIAL,
  type DockUniforms,
  computeDockDip,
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
  const uniforms = new Map<string, unknown>();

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
    uniform1f: vi.fn((loc: { name: string } | null, v: number) => {
      if (loc) uniforms.set(loc.name, v);
    }),
    uniform2f: vi.fn((loc: { name: string } | null, a: number, b: number) => {
      if (loc) uniforms.set(loc.name, [a, b]);
    }),
    uniform3f: vi.fn((loc: { name: string } | null, r: number, g: number, b: number) => {
      if (loc) uniforms.set(loc.name, [r, g, b]);
    }),
    viewport: vi.fn(),
    clearColor: vi.fn(),
    clear: vi.fn(),
    drawArrays: vi.fn(() => {
      counts.drawCalls += 1;
    }),
  };

  return { gl: mock as unknown as WebGL2RenderingContext, counts, uniforms };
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

function makeDockUniforms(seat: number, front: boolean): DockUniforms {
  const palette = resolveDockPaletteRgb(computeSchemePalette("cobalt"));
  return {
    width: 260,
    height: 90,
    scale: 1,
    dpr: 2,
    front,
    seat,
    dip: computeDockDip(seat, 0),
    darkTheme: true,
    filmRgb: palette.film,
    bodyRgb: palette.body,
    metalRgb: palette.metal,
  };
}

describe("WebGL2 canonical two-layer dock shader renderer", () => {
  it("fails closed to false when WebGL2 context is unavailable", () => {
    const glCanvas = document.createElement("canvas");
    vi.spyOn(glCanvas, "getContext").mockReturnValue(null);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createDockRendererOn(compositor);
    const { canvas } = createTargetCanvas();

    expect(renderer.mount(canvas)).toBe(false);
    expect(compositor.hasMaterial(DOCK_MATERIAL.id)).toBe(true);
  });

  it("renders back and front canonical dock passes, handles webglcontextlost, and disposes cleanly", () => {
    const glCanvas = document.createElement("canvas");
    const { gl, counts, uniforms } = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockImplementation((kind: string) =>
      kind === "webgl2" ? gl : null,
    );

    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createDockRendererOn(compositor);
    const { canvas, drawImage } = createTargetCanvas();
    const onLost = vi.fn();

    expect(renderer.mount(canvas, onLost)).toBe(true);
    renderer.resize(260, 90, 2);
    expect(canvas.width).toBe(520);
    expect(canvas.height).toBe(180);

    renderer.render(makeDockUniforms(2, false));
    expect(counts.drawCalls).toBe(1);
    expect(drawImage).toHaveBeenCalledTimes(1);
    expect(uniforms.get("u_front")).toBe(0);
    expect(uniforms.get("u_on")).toBe(1);
    expect(uniforms.get("u_seat")).toBe(2);
    expect(uniforms.get("u_size")).toEqual([260, 90]);

    renderer.render(makeDockUniforms(1.5, true));
    expect(counts.drawCalls).toBe(2);
    expect(uniforms.get("u_front")).toBe(1);
    expect(uniforms.get("u_on")).toBeCloseTo(0.5, 4);
    expect(uniforms.get("u_dip")).toBeCloseTo(1.6, 4);

    // Context loss notifies the caller and pauses draws.
    glCanvas.dispatchEvent(new Event("webglcontextlost"));
    expect(onLost).toHaveBeenCalledTimes(1);
    renderer.render(makeDockUniforms(0, true));
    expect(counts.drawCalls).toBe(2);

    // Context restoration allows drawing again.
    glCanvas.dispatchEvent(new Event("webglcontextrestored"));
    renderer.render(makeDockUniforms(0, true));
    expect(counts.drawCalls).toBe(3);

    renderer.dispose();
    expect(counts.deletedPrograms).toBeGreaterThanOrEqual(1);
    expect(counts.deletedVaos).toBe(1);
  });

  it("maps scheme metals to the canonical brushed-metal linear RGB values", () => {
    expect(resolveDockPaletteRgb(computeSchemePalette("cobalt")).metal).toEqual([0.86, 0.58, 0.22]);
    expect(resolveDockPaletteRgb(computeSchemePalette("lagoon")).metal).toEqual([0.78, 0.36, 0.19]);
    expect(resolveDockPaletteRgb(computeSchemePalette("amber")).metal).toEqual([0.6, 0.68, 0.78]);
  });

  it("uses the canonical two-layer dock shader with stone, brushed metal, cradle, lamps, and latches", () => {
    const frag = DOCK_MATERIAL.frag;
    expect(frag).toContain("float cradle(vec2 q)");
    expect(frag).toContain("float base(vec2 q)");
    expect(frag).toContain("vec3 stone(vec3 n");
    expect(frag).toContain("vec3 metal(vec2 n)");
    expect(frag).toContain("if(u_front<.5)");
    expect(frag).toContain("if(u_front>.5)q.y-=u_dip");
    expect(frag).toContain("vec3 enc(vec3 c)");
  });
});
