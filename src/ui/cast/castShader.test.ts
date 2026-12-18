// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { computeSchemePalette } from "../schemes";
import { createWebGL2CastRenderer } from "./castShader";
import { DEFAULT_LIGHT_DIR, resolveCastPaletteRgb } from "./types";

function createMockWebGL2Context(overrides?: {
  compileOk?: boolean;
  linkOk?: boolean;
}): {
  gl: WebGL2RenderingContext;
  deletedShaders: number;
  deletedPrograms: number;
  deletedVaos: number;
  drawCalls: number;
} {
  const state = { deletedShaders: 0, deletedPrograms: 0, deletedVaos: 0, drawCalls: 0 };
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
      state.deletedShaders += 1;
    }),
    createProgram: vi.fn(() => ({})),
    attachShader: vi.fn(),
    linkProgram: vi.fn(),
    getProgramParameter: vi.fn(() => linkOk),
    deleteProgram: vi.fn(() => {
      state.deletedPrograms += 1;
    }),
    createVertexArray: vi.fn(() => ({})),
    bindVertexArray: vi.fn(),
    deleteVertexArray: vi.fn(() => {
      state.deletedVaos += 1;
    }),
    getUniformLocation: vi.fn((_prog: unknown, name: string) => ({ name })),
    useProgram: vi.fn(),
    uniform1i: vi.fn(),
    uniform1f: vi.fn(),
    uniform2f: vi.fn(),
    uniform3f: vi.fn(),
    viewport: vi.fn(),
    clearColor: vi.fn(),
    clear: vi.fn(),
    drawArrays: vi.fn(() => {
      state.drawCalls += 1;
    }),
  };

  return {
    gl: mock as unknown as WebGL2RenderingContext,
    get deletedShaders() {
      return state.deletedShaders;
    },
    get deletedPrograms() {
      return state.deletedPrograms;
    },
    get deletedVaos() {
      return state.deletedVaos;
    },
    get drawCalls() {
      return state.drawCalls;
    },
  };
}

describe("WebGL2 cast material renderer", () => {
  it("fails closed to false when WebGL2 context is unavailable", () => {
    const canvas = document.createElement("canvas");
    vi.spyOn(canvas, "getContext").mockReturnValue(null);

    const renderer = createWebGL2CastRenderer();
    expect(renderer.mount(canvas)).toBe(false);
    renderer.dispose();
  });

  it("fails closed and cleans up shaders when shader compilation fails", () => {
    const canvas = document.createElement("canvas");
    const mock = createMockWebGL2Context({ compileOk: false });
    vi.spyOn(canvas, "getContext").mockReturnValue(mock.gl);

    const renderer = createWebGL2CastRenderer();
    expect(renderer.mount(canvas)).toBe(false);
    expect(mock.deletedShaders).toBeGreaterThanOrEqual(1);
    expect(mock.deletedPrograms).toBe(0);
  });

  it("renders all five states, downgrades on webglcontextlost, and disposes GL resources", () => {
    const canvas = document.createElement("canvas");
    const mock = createMockWebGL2Context();
    vi.spyOn(canvas, "getContext").mockReturnValue(mock.gl);

    const onContextLost = vi.fn();
    const renderer = createWebGL2CastRenderer();
    expect(renderer.mount(canvas, onContextLost)).toBe(true);

    renderer.resize(160, 48, 2);
    expect(canvas.width).toBe(320);
    expect(canvas.height).toBe(96);

    const rgb = resolveCastPaletteRgb(computeSchemePalette("cobalt"));
    for (const state of ["clear", "filled", "sealed", "raised", "stamped"] as const) {
      renderer.render({
        state,
        fillProgress: state === "clear" ? 0 : 1,
        pressProgress: 0,
        lightDir: DEFAULT_LIGHT_DIR,
        filmRgb: rgb.film,
        bodyRgb: rgb.body,
        deepRgb: rgb.deep,
        reducedMotion: false,
      });
    }
    expect(mock.drawCalls).toBe(5);

    const lostEvent = new Event("webglcontextlost", { cancelable: true });
    canvas.dispatchEvent(lostEvent);
    expect(lostEvent.defaultPrevented).toBe(true);
    expect(onContextLost).toHaveBeenCalledTimes(1);

    // Renders after context loss must be a safe no-op.
    renderer.render({
      state: "filled",
      fillProgress: 1,
      pressProgress: 0,
      lightDir: DEFAULT_LIGHT_DIR,
      filmRgb: rgb.film,
      bodyRgb: rgb.body,
      deepRgb: rgb.deep,
      reducedMotion: false,
    });
    expect(mock.drawCalls).toBe(5);

    renderer.dispose();
    expect(mock.deletedPrograms).toBe(1);
    expect(mock.deletedVaos).toBe(1);
  });
});
