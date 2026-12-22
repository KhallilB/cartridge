import {
  DEFAULT_SCHEME_ID,
  EMPTY_SCHEME_ID,
  SCHEMES,
  SCHEME_IDS,
  type SchemeId,
  isForbiddenLeadHue,
} from "../schemes";

const linear = Array.from({ length: 256 }, (_, i) => {
  const v = i / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
});

function nearestScheme(hue: number): SchemeId {
  let best = DEFAULT_SCHEME_ID;
  let distance = Number.POSITIVE_INFINITY;
  for (const id of SCHEME_IDS) {
    if (id === EMPTY_SCHEME_ID || isForbiddenLeadHue(SCHEMES[id].leadHue)) continue;
    const delta = Math.abs(hue - SCHEMES[id].leadHue);
    const arc = Math.min(delta, 360 - delta);
    if (arc < distance) {
      best = id;
      distance = arc;
    }
  }
  return best;
}

// Null means no loaded game. An empty buffer means the game has no usable art.
export function extractScheme(pixels: Uint8ClampedArray | Uint8Array | null): SchemeId {
  if (pixels === null) return EMPTY_SCHEME_ID;
  if (pixels.length % 4 !== 0) return DEFAULT_SCHEME_ID;
  const weights = new Float64Array(360);
  for (let i = 0; i < pixels.length; i += 4) {
    const alpha = pixels[i + 3] ?? 0;
    if (!alpha) continue;
    const r = linear[pixels[i] ?? 0] ?? 0;
    const g = linear[pixels[i + 1] ?? 0] ?? 0;
    const b = linear[pixels[i + 2] ?? 0] ?? 0;
    // Linear sRGB to OKLab. Only the two chromatic axes affect the vote.
    const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    const yellow = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    const chroma = Math.hypot(a, yellow);
    if (chroma < 0.02) continue;
    const hue = ((Math.atan2(yellow, a) * 180) / Math.PI + 360) % 360;
    if (isForbiddenLeadHue(hue)) continue;
    const bin = Math.floor(hue);
    weights[bin] = (weights[bin] ?? 0) + alpha * chroma;
  }
  const peak = Math.max(...weights);
  return peak === 0 ? DEFAULT_SCHEME_ID : nearestScheme(weights.indexOf(peak) + 0.5);
}
