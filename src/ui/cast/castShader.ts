import type { CastMaterialState, CastRendererPort, CastUniforms } from "./types";

const STATE_INDEX: Readonly<Record<CastMaterialState, number>> = {
  clear: 0,
  filled: 1,
  sealed: 2,
  raised: 3,
  stamped: 4,
};

const VERT_SRC = `#version 300 es
out vec2 v_uv;
void main(){
  vec2 p=vec2(gl_VertexID==1?3.0:-1.0,gl_VertexID==2?3.0:-1.0);
  v_uv=p*0.5+0.5;
  gl_Position=vec4(p,0.0,1.0);
}`;

// Single-pass shader for all 5 cast states under the 10-degree overhead studio light.
const FRAG_SRC = `#version 300 es
precision mediump float;
in vec2 v_uv;
out vec4 fragColor;
uniform int u_state;
uniform float u_fill, u_press;
uniform vec2 u_light;
uniform vec3 u_film, u_body, u_deep;
void main(){
  vec2 p=v_uv*2.0-1.0;
  float bevel=smoothstep(0.84,0.99,max(abs(p.x),abs(p.y)));
  float f=clamp(dot(normalize(p+1e-4),-u_light)*0.5+0.5,0.0,1.0);
  float sweep=smoothstep(u_fill-0.04,u_fill+0.04,v_uv.x-v_uv.y*0.1763);
  vec3 clr=mix(vec3(0.09),vec3(0.24)+vec3(0.06,0.03,0.09)*f,bevel);
  vec3 fill=mix(u_body*(0.86+0.18*f),u_film*(0.65+0.35*f),bevel);
  vec3 col=mix(fill,clr,sweep);
  float a=1.0;
  if(u_state==0){col=clr;a=mix(0.22,0.72,bevel);}
  else if(u_state==2){col=mix(u_deep*0.92,u_deep*0.7,bevel);}
  else if(u_state==3){col=mix(u_body*(0.9+0.2*f)*(1.0-0.08*u_press),u_film*(0.75+0.35*f),bevel);}
  else if(u_state==4){col=mix(u_deep*(0.82+0.12*(1.0-f)),u_body*0.55,bevel);}
  fragColor=vec4(pow(clamp(col,0.0,1.0),vec3(1.0/2.2)),a);
}`;

function compile(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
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

export function createWebGL2CastRenderer(): CastRendererPort {
  let canvasEl: HTMLCanvasElement | null = null;
  let gl: WebGL2RenderingContext | null = null;
  let program: WebGLProgram | null = null;
  let vao: WebGLVertexArrayObject | null = null;
  let locs: Record<string, WebGLUniformLocation | null> | null = null;
  let lost = false;
  let lostCb: (() => void) | undefined;

  const init = (ctx: WebGL2RenderingContext): boolean => {
    const vs = compile(ctx, ctx.VERTEX_SHADER, VERT_SRC);
    const fs = vs ? compile(ctx, ctx.FRAGMENT_SHADER, FRAG_SRC) : null;
    const prog = vs && fs ? ctx.createProgram() : null;
    if (prog && vs && fs) {
      ctx.attachShader(prog, vs);
      ctx.attachShader(prog, fs);
      ctx.linkProgram(prog);
    }
    if (vs) ctx.deleteShader(vs);
    if (fs) ctx.deleteShader(fs);
    if (!prog || !ctx.getProgramParameter(prog, ctx.LINK_STATUS)) {
      if (prog) ctx.deleteProgram(prog);
      return false;
    }
    const arr = ctx.createVertexArray();
    if (!arr) {
      ctx.deleteProgram(prog);
      return false;
    }
    program = prog;
    vao = arr;
    locs = {
      state: ctx.getUniformLocation(prog, "u_state"),
      fill: ctx.getUniformLocation(prog, "u_fill"),
      press: ctx.getUniformLocation(prog, "u_press"),
      light: ctx.getUniformLocation(prog, "u_light"),
      film: ctx.getUniformLocation(prog, "u_film"),
      body: ctx.getUniformLocation(prog, "u_body"),
      deep: ctx.getUniformLocation(prog, "u_deep"),
    };
    return true;
  };

  const onLost = (e: Event): void => {
    e.preventDefault();
    lost = true;
    lostCb?.();
  };
  const onRestored = (): void => {
    if (gl) lost = !init(gl);
  };

  return {
    mount(canvas, onContextLost) {
      const ctx = canvas.getContext("webgl2", {
        alpha: true,
        premultipliedAlpha: true,
        antialias: true,
      });
      if (!ctx || !init(ctx)) return false;
      canvasEl = canvas;
      gl = ctx;
      lost = false;
      lostCb = onContextLost;
      canvas.addEventListener("webglcontextlost", onLost);
      canvas.addEventListener("webglcontextrestored", onRestored);
      return true;
    },
    resize(width, height, dpr) {
      if (!canvasEl || !gl || lost) return;
      const w = Math.max(1, Math.round(width * dpr));
      const h = Math.max(1, Math.round(height * dpr));
      if (canvasEl.width !== w) canvasEl.width = w;
      if (canvasEl.height !== h) canvasEl.height = h;
      gl.viewport(0, 0, w, h);
    },
    render(u: CastUniforms) {
      if (!gl || !program || !vao || !locs || lost) return;
      gl.useProgram(program);
      gl.bindVertexArray(vao);
      gl.uniform1i(locs.state ?? null, STATE_INDEX[u.state]);
      gl.uniform1f(locs.fill ?? null, u.fillProgress);
      gl.uniform1f(locs.press ?? null, u.pressProgress);
      gl.uniform2f(locs.light ?? null, u.lightDir[0], u.lightDir[1]);
      gl.uniform3f(locs.film ?? null, u.filmRgb[0], u.filmRgb[1], u.filmRgb[2]);
      gl.uniform3f(locs.body ?? null, u.bodyRgb[0], u.bodyRgb[1], u.bodyRgb[2]);
      gl.uniform3f(locs.deep ?? null, u.deepRgb[0], u.deepRgb[1], u.deepRgb[2]);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      if (canvasEl) {
        canvasEl.removeEventListener("webglcontextlost", onLost);
        canvasEl.removeEventListener("webglcontextrestored", onRestored);
      }
      if (gl && vao) gl.deleteVertexArray(vao);
      if (gl && program) gl.deleteProgram(program);
      canvasEl = gl = program = vao = locs = null;
      lost = false;
      lostCb = undefined;
    },
  };
}
