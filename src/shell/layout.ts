export const TOOL_IDS = ["entities", "map", "bytes", "changes", "checkpoints"] as const;
export type ToolId = (typeof TOOL_IDS)[number];
export type PaneId = ToolId | "dock";
export type Widths = Readonly<Partial<Record<PaneId, number>>>;

export const RAIL_PX = 48;
export const WIDE_MIN_PX = 1200;
export const CHAT_MIN_PX = 480;
export const DRAWER_MIN_PX = 280;
/** Its width over the chat in a narrow window, as in workbench.css. */
export const DRAWER_NARROW_PX = 480;
export const DOCK_MIN_PX = 320;
/** No real window is wider, so a bigger stored width is damage, not a choice. */
const STORED_MAX_PX = 10_000;

export const DEFAULT_WIDTHS: Readonly<Record<PaneId, number>> = {
  entities: 380,
  map: 860,
  bytes: 620,
  changes: 520,
  checkpoints: 360,
  dock: 420,
};

export type Box = Readonly<Record<"x" | "y" | "w" | "h", number>>;
/** How far the chat floats from the edges of a panel that fills the window. */
export const FLOAT_GAP = 12;

/** Where the chat floats then: at the bottom left, in a space of this size. */
export function floatingChat(width: number, height: number): Box {
  // In a narrow window the panel is shown above the chat, that needs most of the height.
  const share = width < WIDE_MIN_PX - RAIL_PX - 2 ? 0.3 : 0.52;
  const w = width < 1352 ? 320 : 400;
  const h = Math.min(400, Math.max(200, Math.round(height * share)));
  return { x: FLOAT_GAP, y: height - h - FLOAT_GAP, w, h };
}

/** Whether filling this space shows nearly every map no smaller, with a chat of use over it. */
export function hasFillRoom(width: number, height: number, had: boolean): boolean {
  // Once there is room it takes a little less to keep it, so nothing flickers at the limit.
  const more = had ? 0 : 16;
  return width >= 832 + more && height >= 552 + more;
}

/** Part of the way from one place to another. */
export function mixBoxes(from: Box, to: Box, at: number): Box {
  const mix = (side: keyof Box) => from[side] + (to[side] - from[side]) * at;
  return { x: mix("x"), y: mix("y"), w: mix("w"), h: mix("h") };
}

interface Request {
  /** Wanted width in pixels, or null while closed. */
  readonly drawer: number | null;
  readonly dock: number | null;
}

/** Fits both side panes around the chat: the drawer gives way first, then the dock. */
export function resolveWidths(available: number, want: Request) {
  const spare = available - CHAT_MIN_PX;
  const drawerMin = want.drawer === null ? 0 : DRAWER_MIN_PX;
  const fit = (wanted: number | null, min: number, max: number) =>
    wanted === null ? 0 : Math.max(min, Math.min(wanted, max));
  const dock = fit(want.dock, DOCK_MIN_PX, spare - drawerMin);
  const drawer = fit(want.drawer, DRAWER_MIN_PX, spare - dock);
  return { drawer, dock };
}

const isWidth = (v: unknown): v is number => typeof v === "number" && v > 0 && v <= STORED_MAX_PX;

export function parseWidths(raw: string | null): Widths {
  if (!raw) return {};
  try {
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null) return {};
    const known = new Map<string, unknown>(Object.entries(stored));
    const panes: readonly PaneId[] = [...TOOL_IDS, "dock"];
    return Object.fromEntries(
      panes.flatMap((id) => {
        const width = known.get(id);
        return isWidth(width) ? [[id, width]] : [];
      }),
    );
  } catch {
    return {};
  }
}
