export type SchemeId =
  | "lagoon"
  | "cobalt"
  | "aurora"
  | "violet"
  | "plum"
  | "amber"
  | "pine"
  | "smoke";

export type MetalKind = "copper" | "gold" | "silver";

export interface OklchColor {
  readonly l: number;
  readonly c: number;
  readonly h: number;
}

export interface SchemeDefinition {
  readonly id: SchemeId;
  readonly label: string;
  readonly leadHue: number;
  readonly strength: number;
  readonly depth: number;
  readonly ridgeArc: readonly [number, number] | null;
  readonly metal: MetalKind;
}

export interface SchemePalette {
  readonly id: SchemeId;
  readonly label: string;
  readonly film: OklchColor;
  readonly body: OklchColor;
  readonly deep: OklchColor;
  readonly metal: OklchColor;
}

export const SCHEME_IDS: readonly SchemeId[] = [
  "lagoon",
  "cobalt",
  "aurora",
  "violet",
  "plum",
  "amber",
  "pine",
  "smoke",
];

export const DEFAULT_SCHEME_ID: SchemeId = "cobalt";
export const EMPTY_SCHEME_ID: SchemeId = "smoke";

const FILM_L = 0.8;
const FILM_BASE_C = 0.115;
const BODY_BASE_C = 0.155;
const DEEP_L = 0.27;
const DEEP_BASE_C = 0.085;
const GAMUT_SAFETY_RATIO = 0.96;
const RIDGE_PERIOD = 12;

const METAL_HUES: Readonly<Record<MetalKind, number>> = {
  copper: 45,
  gold: 80,
  silver: 250,
};

function def(
  id: SchemeId,
  label: string,
  leadHue: number,
  strength: number,
  depth: number,
  ridgeArc: readonly [number, number] | null,
  metal: MetalKind,
): SchemeDefinition {
  return { id, label, leadHue, strength, depth, ridgeArc, metal };
}

export const SCHEMES: Readonly<Record<SchemeId, SchemeDefinition>> = {
  lagoon: def("lagoon", "Lagoon", 202, 1, 0.485, [-34, 44], "copper"),
  cobalt: def("cobalt", "Cobalt", 262, 1.12, 0.46, [-44, 28], "gold"),
  aurora: def("aurora", "Aurora", 284, 1, 0.385, [-108, 46], "gold"),
  violet: def("violet", "Violet", 306, 1, 0.49, [-40, 28], "gold"),
  plum: def("plum", "Plum", 342, 0.9, 0.42, [-76, 6], "gold"),
  amber: def("amber", "Amber", 62, 1, 0.49, [-16, 30], "silver"),
  pine: def("pine", "Pine", 155, 0.8, 0.4, [-6, 60], "copper"),
  smoke: def("smoke", "Smoke", 262, 0.12, 0.44, null, "gold"),
};

function normalizeHue(deg: number): number {
  const mod = deg % 360;
  return mod < 0 ? mod + 360 : mod;
}

function shortestHueDelta(from: number, to: number): number {
  let d = normalizeHue(to) - normalizeHue(from);
  if (d > 180) d -= 360;
  if (d < -180) d += 360;
  return d;
}

function leanHueToward(from: number, target: number, maxStepDeg: number): number {
  const delta = shortestHueDelta(from, target);
  if (Math.abs(delta) <= maxStepDeg) {
    return normalizeHue(target);
  }
  return normalizeHue(from + Math.sign(delta) * maxStepDeg);
}

// Red 350..40 is reserved for kbui danger so Approve never looks like Delete.
export function isForbiddenLeadHue(hue: number): boolean {
  const h = normalizeHue(hue);
  return h >= 350 || h <= 40;
}

export function resolveMetalForHue(hue: number): MetalKind {
  const opposite = normalizeHue(hue + 180);
  let best: MetalKind = "gold";
  let bestDist = 360;
  for (const metal of ["copper", "gold", "silver"] as const) {
    const dist = Math.abs(shortestHueDelta(opposite, METAL_HUES[metal]));
    if (dist < bestDist) {
      bestDist = dist;
      best = metal;
    }
  }
  return best;
}

export function oklchToLinearSrgb(
  l: number,
  c: number,
  hDeg: number,
): readonly [number, number, number] {
  const hRad = (hDeg * Math.PI) / 180;
  const a = c * Math.cos(hRad);
  const b = c * Math.sin(hRad);
  const l_ = l + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = l - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = l - 0.0894841775 * a - 1.291485548 * b;
  const l3 = l_ * l_ * l_;
  const m3 = m_ * m_ * m_;
  const s3 = s_ * s_ * s_;
  return [
    +4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
    -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
    -0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3,
  ];
}

function inLinearSrgbGamut(l: number, c: number, h: number): boolean {
  const [r, g, b] = oklchToLinearSrgb(l, c, h);
  return r >= 0 && r <= 1 && g >= 0 && g <= 1 && b >= 0 && b <= 1;
}

function maxSrgbChroma(l: number, h: number): number {
  let lo = 0;
  let hi = 0.4;
  for (let i = 0; i < 20; i += 1) {
    const mid = (lo + hi) / 2;
    if (inLinearSrgbGamut(l, mid, h)) {
      lo = mid;
    } else {
      hi = mid;
    }
  }
  return lo;
}

function clampOklch(l: number, c: number, h: number): OklchColor {
  const normH = normalizeHue(h);
  const cappedC = Math.min(Math.max(0, c), maxSrgbChroma(l, normH) * GAMUT_SAFETY_RATIO);
  return { l, c: Number(cappedC.toFixed(5)), h: Number(normH.toFixed(3)) };
}

export function parseSchemeId(raw: unknown): SchemeId {
  if (typeof raw === "string") {
    for (const id of SCHEME_IDS) {
      if (id === raw) return id;
    }
  }
  return DEFAULT_SCHEME_ID;
}

export function computeSchemePalette(id: SchemeId): SchemePalette {
  const def = SCHEMES[id];
  const filmHue = leanHueToward(def.leadHue, 90, 14);
  const deepHue = leanHueToward(def.leadHue, 275, 16);
  const metalHue = METAL_HUES[def.metal];
  const metalC = def.metal === "silver" ? 0.02 : 0.095;
  return {
    id: def.id,
    label: def.label,
    film: clampOklch(FILM_L, FILM_BASE_C * def.strength, filmHue),
    body: clampOklch(def.depth, BODY_BASE_C * def.strength, def.leadHue),
    deep: clampOklch(DEEP_L, DEEP_BASE_C * def.strength, deepHue),
    metal: clampOklch(0.76, metalC, metalHue),
  };
}

export function ridgeColor(id: SchemeId, revisionIndex: number): OklchColor {
  const def = SCHEMES[id];
  const idx = Math.max(0, Math.floor(revisionIndex));
  const l = idx % 2 === 0 ? 0.83 : 0.72;
  if (def.ridgeArc === null) {
    return clampOklch(l, 0.015, def.leadHue);
  }
  const [startOffset, endOffset] = def.ridgeArc;
  const phase = idx % RIDGE_PERIOD;
  const half = RIDGE_PERIOD / 2;
  const t = phase <= half ? phase / half : (RIDGE_PERIOD - phase) / half;
  const hue = def.leadHue + startOffset + (endOffset - startOffset) * t;
  return clampOklch(l, 0.11 * def.strength, hue);
}

export function formatOklch(color: OklchColor): string {
  return `oklch(${color.l} ${color.c} ${color.h})`;
}

export function schemeToCssVars(id: SchemeId): Readonly<Record<string, string>> {
  const p = computeSchemePalette(id);
  return {
    "--crt-lead-film": formatOklch(p.film),
    "--crt-lead-body": formatOklch(p.body),
    "--crt-lead-deep": formatOklch(p.deep),
    "--crt-metal": formatOklch(p.metal),
  };
}
