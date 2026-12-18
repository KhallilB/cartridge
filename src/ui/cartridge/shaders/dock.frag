#version 300 es
precision mediump float;

in vec2 v_uv;
out vec4 fragColor;

uniform float u_seat;
uniform float u_dip;
uniform float u_detail;
uniform float u_dark;
uniform vec2 u_light;
uniform vec3 u_lead;
uniform vec3 u_metal;

void main() {
  float dipOffset = u_dip * 0.04;
  vec2 uv = vec2(v_uv.x, clamp(v_uv.y - dipOffset, 0.0, 1.0));

  // Matte stone base: graphite (#17191d) or chalk (#f5f6f8), never tinted.
  vec3 stoneBase = mix(vec3(0.91, 0.92, 0.93), vec3(0.08, 0.09, 0.11), u_dark);
  vec3 stoneWell = mix(vec3(0.78, 0.79, 0.82), vec3(0.04, 0.05, 0.06), u_dark);

  // Posts with 10-degree slanted tops framing the central recessed slot.
  float inPostX = step(0.11, abs(uv.x - 0.5) * 2.0 - 0.66);
  float postSlope = 0.74 - abs(uv.x - 0.5) * 0.1763;
  float inPost = inPostX * step(uv.y, postSlope);
  float inBase = step(uv.y, 0.42);

  // Latches on inner post walls: halfway when unseated, down when seated.
  float latchY = mix(0.54, 0.36, clamp(u_seat, 0.0, 1.0));
  float inLatch = step(abs(abs(uv.x - 0.5) - 0.34), 0.03) * step(abs(uv.y - latchY), 0.05);

  float shape = max(max(inPost, inBase), inLatch);
  if (shape < 0.5) {
    fragColor = vec4(0.0);
    return;
  }

  // Subtle 10-degree directional shading across matte stone.
  float lightShade = clamp(dot(normalize(vec2(uv.x - 0.5, uv.y - 0.5) + 1e-4), -u_light) * 0.5 + 0.5, 0.0, 1.0);
  vec3 col = mix(stoneWell, stoneBase * (0.9 + 0.14 * lightShade), inBase * 0.65 + inPost * 0.35);

  // Fine step around edge fades out at 88px (u_detail -> 0).
  float edgeDist = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
  float edgeStep = smoothstep(0.02, 0.04, edgeDist) * (1.0 - smoothstep(0.04, 0.065, edgeDist));
  col += vec3(0.04) * edgeStep * u_detail;

  // Contact springs visible only while unseated (1.0 - u_seat) across the central well.
  float inWellX = step(abs(uv.x - 0.5), 0.28);
  float springBand = inWellX * step(0.32, uv.y) * step(uv.y, 0.46);
  float springTooth = step(0.45, fract((uv.x - 0.22) * 14.0));
  col = mix(col, u_metal, springBand * springTooth * (1.0 - clamp(u_seat, 0.0, 1.0)));

  // Alignment key block in the exact middle of the slot.
  float inKey = step(abs(uv.x - 0.5), 0.025) * step(0.30, uv.y) * step(uv.y, 0.44);
  col = mix(col, stoneWell * 0.7, inKey);

  col = mix(col, mix(stoneBase * 0.75, u_lead, u_seat * 0.6), inLatch);

  // Center-out contact lights along the rail while seated.
  float distFromCenter = abs(uv.x - 0.5) / 0.28;
  float lightLit = smoothstep(distFromCenter - 0.08, distFromCenter + 0.08, clamp(u_seat, 0.0, 1.0));
  float inLightRow = inWellX * step(0.14, uv.y) * step(uv.y, 0.20) * springTooth;
  col = mix(col, u_lead * 1.15, inLightRow * lightLit * clamp(u_seat, 0.0, 1.0));

  vec3 srgb = pow(clamp(col, 0.0, 1.0), vec3(1.0 / 2.2));
  fragColor = vec4(srgb, 1.0);
}
