#version 300 es
precision mediump float;

in vec2 v_uv;
out vec4 fragColor;

uniform int u_state;
uniform float u_fill;
uniform float u_press;
uniform vec2 u_light;
uniform vec3 u_film;
uniform vec3 u_body;
uniform vec3 u_deep;

void main() {
  vec2 p = v_uv * 2.0 - 1.0;
  float bevel = smoothstep(0.84, 0.99, max(abs(p.x), abs(p.y)));
  float facing = clamp(dot(normalize(p + 1e-4), -u_light) * 0.5 + 0.5, 0.0, 1.0);
  float sweepCoord = (v_uv.x - v_uv.y * 0.1763 + 0.1763) / 1.1763;
  float fillEdge = mix(-0.04, 1.04, clamp(u_fill, 0.0, 1.0));
  float sweep = smoothstep(fillEdge - 0.04, fillEdge + 0.04, sweepCoord);

  vec3 clearCol = mix(vec3(0.09), vec3(0.24) + vec3(0.06, 0.03, 0.09) * facing, bevel);
  float clearAlpha = mix(0.22, 0.72, bevel);
  vec3 filledCol = mix(u_body * (0.86 + 0.18 * facing), u_film * (0.65 + 0.35 * facing), bevel);
  vec3 col = mix(filledCol, clearCol, sweep);
  float alpha = mix(1.0, clearAlpha, sweep);

  if (u_state == 0) {
    col = clearCol;
    alpha = clearAlpha;
  } else if (u_state == 2) {
    col = mix(u_deep * 0.92, u_deep * 0.7, bevel);
    alpha = 1.0;
  } else if (u_state == 3) {
    float lift = 1.0 - 0.08 * u_press;
    col = mix(u_body * (0.9 + 0.2 * facing) * lift, u_film * (0.75 + 0.35 * facing), bevel);
    alpha = 1.0;
  } else if (u_state == 4) {
    col = mix(u_deep * (0.82 + 0.12 * (1.0 - facing)), u_body * 0.55, bevel);
    alpha = 1.0;
  }

  vec3 srgb = pow(clamp(col, 0.0, 1.0), vec3(1.0 / 2.2));
  fragColor = vec4(srgb * alpha, alpha);
}
