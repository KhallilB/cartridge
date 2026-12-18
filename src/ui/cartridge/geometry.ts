import { type OklchColor, type SchemeId, formatOklch, ridgeColor } from "../schemes";

// "unknown" draws a plain ridge: the runtime does not record who made a revision yet.
export type RevisionProvenance = "user" | "agent" | "unknown";
export type RidgePattern = "fine-cuts" | "split-light" | "plain";

const RIDGE_PATTERNS: Readonly<Record<RevisionProvenance, RidgePattern>> = {
  user: "fine-cuts",
  agent: "split-light",
  unknown: "plain",
};

export interface RevisionEntry {
  readonly id: string;
  readonly index: number;
  readonly provenance: RevisionProvenance;
  readonly label?: string;
}

export interface CoreSampleRidge {
  readonly id: string;
  readonly index: number;
  readonly slot: number;
  readonly provenance: RevisionProvenance;
  readonly pattern: RidgePattern;
  readonly color: OklchColor;
  readonly cssColor: string;
  readonly lightness: 0.83 | 0.72;
  readonly label?: string;
}

export interface DetailVisibility {
  readonly traces: number;
  readonly fineCuts: number;
  readonly partingLine: number;
  readonly dockEdgeStep: number;
  readonly edgeRadiusPx: number;
}

// Canonical proportions from docs/design-language.md (§Shape, §The dock).
export const CARTRIDGE_BOX = {
  width: 192,
  height: 124,
  topLevelWidth: 112,
  shoulderDeg: 10,
  footWidth: 144,
  footHeight: 20,
  windowWidth: 117,
  windowHeight: 78,
  outerRadius: 8,
  windowRadius: 4,
  inset: 5,
  // 13 contacts per side at 4.5-unit pitch across ax in [4.5, 63], matching cast.frag and dock.frag.
  contactCount: 26,
} as const;

export const DOCK_BOX = {
  width: 246,
  postAboveFoot: 27,
  baseBelowFoot: 31,
  renderWidthPx: 88,
} as const;

export const MAX_VISIBLE_RIDGES = 6;

const DETAIL_FULL_WIDTH_PX = 200;
const DETAIL_HIDDEN_WIDTH_PX = 105;
const EDGE_MIN_PX = 2;
const EDGE_MAX_PX = 6.5;
const EDGE_MAX_WIDTH_PX = 320;

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

export function computeDetailVisibility(widthPx: number): DetailVisibility {
  const safeW = Number.isFinite(widthPx) ? Math.max(0, widthPx) : 0;
  const detail = clamp01(
    (safeW - DETAIL_HIDDEN_WIDTH_PX) / (DETAIL_FULL_WIDTH_PX - DETAIL_HIDDEN_WIDTH_PX),
  );
  const edgeT = clamp01(
    (safeW - DOCK_BOX.renderWidthPx) / (EDGE_MAX_WIDTH_PX - DOCK_BOX.renderWidthPx),
  );
  const edgeRadiusPx = Number((EDGE_MIN_PX + (EDGE_MAX_PX - EDGE_MIN_PX) * edgeT).toFixed(2));
  return {
    traces: detail,
    fineCuts: detail,
    partingLine: detail,
    dockEdgeStep: detail,
    edgeRadiusPx,
  };
}

export function buildCartridgeOutlinePath(): string {
  const { width, height, topLevelWidth, shoulderDeg, footWidth, footHeight, outerRadius } =
    CARTRIDGE_BOX;
  const r = outerRadius;
  const rad = (shoulderDeg * Math.PI) / 180;
  const shoulderRun = (width - topLevelWidth) / 2;
  const shoulderDrop = Number((shoulderRun * Math.tan(rad)).toFixed(2));
  const dx = Number((r * Math.cos(rad)).toFixed(2));
  const dy = Number((r * Math.sin(rad)).toFixed(2));
  const bodyBottom = height - footHeight;
  const footLeft = (width - footWidth) / 2;
  const footRight = width - footLeft;
  const topLeftX = shoulderRun;
  const topRightX = width - shoulderRun;
  return [
    `M ${topLeftX + r},0`,
    `L ${topRightX - r},0`,
    `Q ${topRightX},0 ${Number((topRightX + dx).toFixed(2))},${dy}`,
    `L ${Number((width - dx).toFixed(2))},${Number((shoulderDrop - dy).toFixed(2))}`,
    `Q ${width},${shoulderDrop} ${width},${Number((shoulderDrop + r).toFixed(2))}`,
    `L ${width},${bodyBottom - r}`,
    `Q ${width},${bodyBottom} ${width - r},${bodyBottom}`,
    `L ${footRight},${bodyBottom}`,
    `L ${footRight},${height - r}`,
    `Q ${footRight},${height} ${footRight - r},${height}`,
    `L ${footLeft + r},${height}`,
    `Q ${footLeft},${height} ${footLeft},${height - r}`,
    `L ${footLeft},${bodyBottom}`,
    `L ${r},${bodyBottom}`,
    `Q 0,${bodyBottom} 0,${bodyBottom - r}`,
    `L 0,${Number((shoulderDrop + r).toFixed(2))}`,
    `Q 0,${shoulderDrop} ${dx},${Number((shoulderDrop - dy).toFixed(2))}`,
    `L ${Number((topLeftX - dx).toFixed(2))},${dy}`,
    `Q ${topLeftX},0 ${topLeftX + r},0`,
    "Z",
  ].join(" ");
}

export function computeCoreSampleRidges(
  revisions: readonly RevisionEntry[],
  scheme: SchemeId,
): readonly CoreSampleRidge[] {
  if (revisions.length === 0) return [];
  const visible = revisions.slice(-MAX_VISIBLE_RIDGES).reverse();
  return visible.map((rev, slot) => {
    const safeIndex = Number.isFinite(rev.index) ? Math.max(0, Math.floor(rev.index)) : 0;
    const color = ridgeColor(scheme, safeIndex);
    const lightness: 0.83 | 0.72 = safeIndex % 2 === 0 ? 0.83 : 0.72;
    return {
      id: rev.id,
      index: safeIndex,
      slot,
      provenance: rev.provenance,
      pattern: RIDGE_PATTERNS[rev.provenance],
      color,
      cssColor: formatOklch(color),
      lightness,
      label: rev.label,
    };
  });
}

export function describeProvenance(
  ridges: readonly { readonly provenance: RevisionProvenance }[],
): string {
  const count = (p: RevisionProvenance) => ridges.filter((r) => r.provenance === p).length;
  const unknown = count("unknown");
  const known = `${count("user")} user, ${count("agent")} agent`;
  if (unknown === 0) return known;
  const unrecorded = `${unknown} author not recorded`;
  return unknown === ridges.length ? unrecorded : `${known}, ${unrecorded}`;
}
