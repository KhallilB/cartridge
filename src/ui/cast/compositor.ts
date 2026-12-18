import type { CastMaterialDefinition } from "./types";

interface CompiledProgram {
  readonly program: WebGLProgram;
  readonly locs: Readonly<Record<string, WebGLUniformLocation | null>>;
}

export type UniformSetter = (
  gl: WebGL2RenderingContext,
  locs: Readonly<Record<string, WebGLUniformLocation | null>>,
) => void;

export interface DrawOptions {
  readonly clipBottomPx?: number;
  readonly textureSource?: TexImageSource | null;
}

export interface SharedWebGL2Compositor {
  registerMaterial(def: CastMaterialDefinition): void;
  hasMaterial(id: string): boolean;
  acquire(materialId: string, onContextLost?: () => void): boolean;
  draw(
    materialId: string,
    target: HTMLCanvasElement,
    targetCtx: CanvasRenderingContext2D,
    setUniforms: UniformSetter,
    options?: DrawOptions,
  ): void;
  release(onContextLost?: () => void): void;
}

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const s = gl.createShader(type);
  if (!s) return null;
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    gl.deleteShader(s);
    return null;
  }
  return s;
}

function buildProgram(
  gl: WebGL2RenderingContext,
  def: CastMaterialDefinition,
): CompiledProgram | null {
  const vs = compileShader(gl, gl.VERTEX_SHADER, def.vert);
  const fs = vs ? compileShader(gl, gl.FRAGMENT_SHADER, def.frag) : null;
  const prog = vs && fs ? gl.createProgram() : null;
  if (prog && vs && fs) {
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
  }
  if (vs) gl.deleteShader(vs);
  if (fs) gl.deleteShader(fs);
  if (!prog || !gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    if (prog) gl.deleteProgram(prog);
    return null;
  }
  const locs: Record<string, WebGLUniformLocation | null> = {};
  for (const name of def.uniformNames) {
    locs[name] = gl.getUniformLocation(prog, name);
  }
  return { program: prog, locs };
}

// Single shared WebGL2 context across all mounted surfaces to avoid browser context-limit eviction.
export function createWebGL2Compositor(
  createCanvas: () => HTMLCanvasElement = () => document.createElement("canvas"),
): SharedWebGL2Compositor {
  const defs = new Map<string, CastMaterialDefinition>();
  const programs = new Map<string, CompiledProgram>();
  const lostListeners = new Set<() => void>();

  let glCanvas: HTMLCanvasElement | null = null;
  let gl: WebGL2RenderingContext | null = null;
  let vao: WebGLVertexArrayObject | null = null;
  let tex: WebGLTexture | null = null;
  let refCount = 0;
  let lost = false;

  const teardown = (): void => {
    if (glCanvas) {
      glCanvas.removeEventListener("webglcontextlost", onLost);
      glCanvas.removeEventListener("webglcontextrestored", onRestored);
    }
    if (gl) {
      for (const compiled of programs.values()) gl.deleteProgram(compiled.program);
      if (tex) gl.deleteTexture(tex);
      if (vao) gl.deleteVertexArray(vao);
    }
    programs.clear();
    glCanvas = gl = vao = tex = null;
    lost = false;
  };

  const onLost = (e: Event): void => {
    e.preventDefault();
    lost = true;
    for (const cb of lostListeners) cb();
  };

  const onRestored = (): void => {
    if (!gl) return;
    programs.clear();
    tex = null;
    vao = gl.createVertexArray();
    lost = !vao;
  };

  const ensureContext = (): boolean => {
    if (gl && vao && !lost) return true;
    if (lost) return false;
    const canvas = createCanvas();
    const ctx = canvas.getContext("webgl2", {
      alpha: true,
      premultipliedAlpha: true,
      antialias: true,
    });
    if (!ctx) return false;
    const arr = ctx.createVertexArray();
    if (!arr) return false;
    glCanvas = canvas;
    gl = ctx;
    vao = arr;
    canvas.addEventListener("webglcontextlost", onLost);
    canvas.addEventListener("webglcontextrestored", onRestored);
    return true;
  };

  const ensureProgram = (materialId: string): CompiledProgram | null => {
    const cached = programs.get(materialId);
    if (cached) return cached;
    const def = defs.get(materialId);
    if (!gl || !def) return null;
    const compiled = buildProgram(gl, def);
    if (!compiled) return null;
    programs.set(materialId, compiled);
    return compiled;
  };

  return {
    registerMaterial(def) {
      const existing = programs.get(def.id);
      if (existing) {
        if (gl) gl.deleteProgram(existing.program);
        programs.delete(def.id);
      }
      defs.set(def.id, def);
    },
    hasMaterial(id) {
      return defs.has(id);
    },
    acquire(materialId, onContextLost) {
      if (!ensureContext()) return false;
      if (!ensureProgram(materialId)) {
        if (refCount === 0) teardown();
        return false;
      }
      refCount += 1;
      if (onContextLost) lostListeners.add(onContextLost);
      return true;
    },
    draw(materialId, target, targetCtx, setUniforms, options) {
      if (!glCanvas || !gl || !vao || lost) return;
      const compiled = ensureProgram(materialId);
      if (!compiled) return;
      const w = Math.max(1, target.width);
      const h = Math.max(1, target.height);
      if (glCanvas.width < w) glCanvas.width = w;
      if (glCanvas.height < h) glCanvas.height = h;
      gl.viewport(0, 0, w, h);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      const clipBottom = Math.max(0, Math.min(h, Math.round(options?.clipBottomPx ?? 0)));
      if (clipBottom > 0) {
        gl.enable(gl.SCISSOR_TEST);
        gl.scissor(0, clipBottom, w, Math.max(0, h - clipBottom));
      }
      if (options?.textureSource) {
        if (!tex) {
          tex = gl.createTexture();
          if (tex) {
            gl.bindTexture(gl.TEXTURE_2D, tex);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
          }
        }
        if (tex) {
          gl.activeTexture(gl.TEXTURE0);
          gl.bindTexture(gl.TEXTURE_2D, tex);
          gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
          gl.texImage2D(
            gl.TEXTURE_2D,
            0,
            gl.RGBA,
            gl.RGBA,
            gl.UNSIGNED_BYTE,
            options.textureSource,
          );
        }
      }
      gl.useProgram(compiled.program);
      gl.bindVertexArray(vao);
      setUniforms(gl, compiled.locs);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      if (clipBottom > 0) gl.disable(gl.SCISSOR_TEST);
      targetCtx.clearRect(0, 0, w, h);
      targetCtx.drawImage(glCanvas, 0, glCanvas.height - h, w, h, 0, 0, w, h);
    },
    release(onContextLost) {
      if (onContextLost) lostListeners.delete(onContextLost);
      refCount = Math.max(0, refCount - 1);
      if (refCount === 0) teardown();
    },
  };
}
