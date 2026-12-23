// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { computeSchemePalette } from "../schemes";
import {
  CAST_MATERIAL,
  createCartridgeRendererOn,
  createCastRendererOn,
  createSharedCompositor,
} from "./castShader";
import { DEFAULT_LIGHT_DIR, resolveCastPaletteRgb } from "./types";

function createMockWebGL2Context(overrides?: { compileOk?: boolean; linkOk?: boolean }) {
  const counts = {
    shadersCreated: 0,
    deletedShaders: 0,
    programsCreated: 0,
    deletedPrograms: 0,
    deletedVaos: 0,
    deletedTextures: 0,
    drawCalls: 0,
    scissorCalls: 0,
    texUploads: 0,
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
    SCISSOR_TEST: 0x0c11,
    TEXTURE0: 0x84c0,
    TEXTURE_2D: 0x0de1,
    TEXTURE_MIN_FILTER: 0x2801,
    TEXTURE_MAG_FILTER: 0x2800,
    TEXTURE_WRAP_S: 0x2802,
    TEXTURE_WRAP_T: 0x2803,
    LINEAR: 0x2601,
    LINEAR_MIPMAP_LINEAR: 0x2703,
    CLAMP_TO_EDGE: 0x812f,
    UNPACK_FLIP_Y_WEBGL: 0x9240,
    RGBA: 0x1908,
    UNSIGNED_BYTE: 0x1401,
    createShader: vi.fn(() => {
      counts.shadersCreated += 1;
      return {};
    }),
    shaderSource: vi.fn(),
    compileShader: vi.fn(),
    getShaderParameter: vi.fn(() => compileOk),
    deleteShader: vi.fn(() => {
      counts.deletedShaders += 1;
    }),
    createProgram: vi.fn(() => {
      counts.programsCreated += 1;
      return {};
    }),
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
    uniform1i: vi.fn((loc: { name: string } | null, v: number) => {
      if (loc) uniforms.set(loc.name, v);
    }),
    uniform1f: vi.fn((loc: { name: string } | null, v: number) => {
      if (loc) uniforms.set(loc.name, v);
    }),
    uniform2f: vi.fn((loc: { name: string } | null, a: number, b: number) => {
      if (loc) uniforms.set(loc.name, [a, b]);
    }),
    uniform3f: vi.fn((loc: { name: string } | null, r: number, g: number, b: number) => {
      if (loc) uniforms.set(loc.name, [r, g, b]);
    }),
    uniform3fv: vi.fn((loc: { name: string } | null, v: Float32Array | readonly number[]) => {
      if (loc) uniforms.set(loc.name, Array.from(v));
    }),
    uniform4f: vi.fn((loc: { name: string } | null, a: number, b: number, c: number, d: number) => {
      if (loc) uniforms.set(loc.name, [a, b, c, d]);
    }),
    uniformMatrix2fv: vi.fn(),
    enable: vi.fn(),
    disable: vi.fn(),
    scissor: vi.fn(() => {
      counts.scissorCalls += 1;
    }),
    createTexture: vi.fn(() => ({})),
    activeTexture: vi.fn(),
    bindTexture: vi.fn(),
    texParameteri: vi.fn(),
    pixelStorei: vi.fn(),
    texImage2D: vi.fn(() => {
      counts.texUploads += 1;
    }),
    generateMipmap: vi.fn(),
    deleteTexture: vi.fn(() => {
      counts.deletedTextures += 1;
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

function makeSampleUniforms(state: "clear" | "filled" | "sealed" | "raised" | "stamped") {
  const rgb = resolveCastPaletteRgb(computeSchemePalette("cobalt"));
  return {
    state,
    fillProgress: state === "clear" ? 0 : 1,
    pressProgress: 0,
    lightDir: DEFAULT_LIGHT_DIR,
    filmRgb: rgb.film,
    bodyRgb: rgb.body,
    deepRgb: rgb.deep,
    reducedMotion: false,
  };
}

describe("Shared WebGL2 cast compositor and material registry", () => {
  it("fails closed to false when WebGL2 context is unavailable", () => {
    const glCanvas = document.createElement("canvas");
    vi.spyOn(glCanvas, "getContext").mockReturnValue(null);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createCastRendererOn(compositor);
    const { canvas } = createTargetCanvas();

    expect(renderer.mount(canvas)).toBe(false);
    renderer.dispose();
  });

  it("fails closed and cleans up shaders when shader compilation fails", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context({ compileOk: false });
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createCastRendererOn(compositor);
    const { canvas } = createTargetCanvas();

    expect(renderer.mount(canvas)).toBe(false);
    expect(mock.counts.deletedShaders).toBeGreaterThanOrEqual(1);
    expect(mock.counts.programsCreated).toBe(0);
  });

  it("shares one WebGL2 context and compiled program across 12 mounted surfaces", () => {
    let glCanvasCreations = 0;
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    const getCtxSpy = vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);

    const compositor = createSharedCompositor(() => {
      glCanvasCreations += 1;
      return glCanvas;
    });

    const targets = Array.from({ length: 12 }, () => createTargetCanvas());
    const renderers = targets.map(() => createCastRendererOn(compositor));
    const lostHandlers = targets.map(() => vi.fn());

    renderers.forEach((r, i) => {
      expect(r.mount(targets[i]!.canvas, lostHandlers[i])).toBe(true);
      r.resize(120, 44, 2);
      r.render(makeSampleUniforms("filled"));
    });

    expect(glCanvasCreations).toBe(1);
    expect(getCtxSpy).toHaveBeenCalledTimes(1);
    expect(mock.counts.programsCreated).toBe(1);
    expect(mock.counts.drawCalls).toBe(12);
    expect(targets[0]!.drawImage).toHaveBeenCalledTimes(1);

    // Context loss on the shared GL canvas notifies all 12 surfaces and halts draws.
    const lostEvent = new Event("webglcontextlost", { cancelable: true });
    glCanvas.dispatchEvent(lostEvent);
    expect(lostEvent.defaultPrevented).toBe(true);
    for (const cb of lostHandlers) {
      expect(cb).toHaveBeenCalledTimes(1);
    }
    renderers[0]!.render(makeSampleUniforms("sealed"));
    expect(mock.counts.drawCalls).toBe(12);

    // GL resources are freed only when the final mounted surface disposes.
    for (let i = 0; i < 11; i += 1) {
      renderers[i]!.dispose();
    }
    expect(mock.counts.deletedPrograms).toBe(0);
    renderers[11]!.dispose();
    expect(mock.counts.deletedPrograms).toBe(1);
    expect(mock.counts.deletedVaos).toBe(1);
  });

  it("supports registering additional materials on the shared compositor", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);

    compositor.registerMaterial({
      id: "dock",
      vert: "#version 300 es\nvoid main(){gl_Position=vec4(0.0);}",
      frag: "#version 300 es\nprecision mediump float;out vec4 c;void main(){c=vec4(1.0);}",
      uniformNames: ["u_light"],
    });

    expect(compositor.hasMaterial("cast")).toBe(true);
    expect(compositor.hasMaterial("dock")).toBe(true);
  });

  it("invalidates and deletes cached GL program when registerMaterial overwrites an existing id", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createCastRendererOn(compositor);
    const { canvas } = createTargetCanvas();

    expect(renderer.mount(canvas)).toBe(true);
    expect(mock.counts.programsCreated).toBe(1);

    compositor.registerMaterial({
      id: "cast",
      vert: "#version 300 es\nvoid main(){gl_Position=vec4(0.0);}",
      frag: "#version 300 es\nprecision mediump float;out vec4 c;void main(){c=vec4(1.0);}",
      uniformNames: ["u_state"],
    });
    expect(mock.counts.deletedPrograms).toBe(1);

    renderer.render(makeSampleUniforms("filled"));
    expect(mock.counts.programsCreated).toBe(2);
    renderer.dispose();
  });

  it("releases prior compositor ref if mount is called twice on the same renderer", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createCastRendererOn(compositor);
    const first = createTargetCanvas();
    const second = createTargetCanvas();

    expect(renderer.mount(first.canvas)).toBe(true);
    expect(renderer.mount(second.canvas)).toBe(true);
    renderer.dispose();
    expect(mock.counts.deletedPrograms).toBe(mock.counts.programsCreated);
    expect(mock.counts.deletedVaos).toBe(2);
  });

  it("uses the canonical JC cast/cartridge shader with clear glass, traces, ridges, and art texture", () => {
    const frag = CAST_MATERIAL.frag;
    expect(frag).toContain("float body(vec2 c");
    expect(frag).toContain("float slab(vec2 c");
    expect(frag).toContain("float window(vec2 c");
    expect(frag).toContain("float traces(vec2 q)");
    expect(frag).toContain("vec3 glass(vec2 p");
    expect(frag).toContain("u_ribs");
    expect(frag).toContain("u_tex");
  });

  it("renders a cartridge shot with ribs, art texture upload, floor scissoring, and texture cleanup", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const renderer = createCartridgeRendererOn(compositor);
    const { canvas } = createTargetCanvas();
    const rgb = resolveCastPaletteRgb(computeSchemePalette("cobalt"));
    const artCanvas = document.createElement("canvas");

    expect(renderer.mount(canvas)).toBe(true);
    renderer.resize(260, 196, 2);
    renderer.render({
      width: 260,
      height: 196,
      dpr: 2,
      cx: 130,
      cy: 105,
      halfWidth: 96,
      radius: 8,
      darkTheme: true,
      live: 1,
      press: 0,
      point: [0.5, 0.5],
      floor: 148,
      filmRgb: rgb.film,
      bodyRgb: rgb.body,
      deepRgb: rgb.deep,
      metalRgb: [0.86, 0.58, 0.22],
      ribs: [
        { filmRgb: rgb.film, agent: false },
        { filmRgb: rgb.body, agent: true },
      ],
      ribShift: 0,
      art: { source: artCanvas, on: 1, x: 70, y: 49, w: 120, h: 80 },
    });

    expect(mock.counts.drawCalls).toBe(1);
    expect(mock.counts.texUploads).toBe(1);
    expect(mock.counts.scissorCalls).toBe(1);
    expect(mock.uniforms.get("u_shape")).toBe(1);
    expect(mock.uniforms.get("u_ribs")).toEqual([2, 0]);
    expect(mock.uniforms.get("u_live")).toBe(1);

    renderer.dispose();
    expect(mock.counts.deletedTextures).toBe(1);
    expect(mock.counts.deletedVaos).toBe(1);
  });

  it("uploads an unchanging texture once, and again after the graphics context comes back", () => {
    const glCanvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(glCanvas, "getContext").mockReturnValue(mock.gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const { canvas } = createTargetCanvas();
    const staticTexture = document.createElement("canvas");
    const ctx = canvas.getContext("2d")!;
    const draw = () => compositor.draw("cast", canvas, ctx, () => {}, { staticTexture });

    compositor.acquire("cast");
    draw();
    draw();
    expect(mock.counts.texUploads).toBe(1);

    glCanvas.dispatchEvent(new Event("webglcontextlost", { cancelable: true }));
    glCanvas.dispatchEvent(new Event("webglcontextrestored"));
    draw();
    expect(mock.counts.texUploads).toBe(2);
    compositor.release();
    expect(mock.counts.deletedTextures).toBe(1);
  });

  it("mixes a frame into the last one only when asked", () => {
    const glCanvas = document.createElement("canvas");
    vi.spyOn(glCanvas, "getContext").mockReturnValue(createMockWebGL2Context().gl);
    const compositor = createSharedCompositor(() => glCanvas);
    const { canvas } = createTargetCanvas();
    const alphas: number[] = [];
    const clearRect = vi.fn();
    const ctx = { globalAlpha: 1, clearRect, drawImage: () => alphas.push(ctx.globalAlpha) };
    const target = ctx as unknown as CanvasRenderingContext2D;
    compositor.acquire("cast");
    compositor.draw("cast", canvas, target, () => {}, { blend: 0.25 });
    expect(clearRect).not.toHaveBeenCalled();
    compositor.draw("cast", canvas, target, () => {});
    expect(clearRect).toHaveBeenCalledTimes(1);
    expect(alphas).toEqual([0.25, 1]);
  });
});
