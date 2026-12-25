import type { Rect } from "./camera";

/** From this width the editor stands beside the map, and below it under the map. */
export const BESIDE_PX = 640;
const [EDITOR_MIN, EDITOR_MAX] = [328, 440];
/** In a filled window, the editor and the chat float this far from its edges and each other. */
const GAP = 12;

/** Where everything stands in a map's space, measured from the corner of that space. */
export interface MapLayout {
  readonly stage: Rect;
  /** The editor, or the list while nobody is picked. Without a size when neither is open. */
  readonly editor: Rect;
  readonly chat: Rect | null;
  /** The largest part of the stage that nothing covers, measured from the stage's own corner. */
  readonly clear: Rect;
}

const rect = (x: number, y: number, w: number, h: number): Rect => ({
  x,
  y,
  w: Math.max(0, w),
  h: Math.max(0, h),
});

/** `full` is a filled window, where the map is under everything and the chat comes along. */
export function mapLayout(w: number, h: number, full: boolean, editorOpen: boolean): MapLayout {
  const wide = editorOpen ? Math.round(Math.min(EDITOR_MAX, Math.max(EDITOR_MIN, w * 0.45))) : 0;
  if (full) {
    const stage = rect(0, 0, w, h);
    const taken = editorOpen ? wide + 2 * GAP : 0;
    const editor = rect(w - wide - (editorOpen ? GAP : 0), GAP, wide, h - 2 * GAP);
    const [chatW, chatH] = [w < 1000 ? 320 : 400, Math.min(400, Math.round(h * 0.52))];
    const chat = rect(GAP, h - chatH - GAP, chatW, chatH);
    const above = rect(0, 0, w - taken, chat.y - GAP);
    const besideChat = rect(chatW + 2 * GAP, 0, w - taken - chatW - 2 * GAP, h);
    const clear = above.w * above.h > besideChat.w * besideChat.h ? above : besideChat;
    return { stage, editor, chat, clear };
  }
  const isBeside = w >= BESIDE_PX;
  const high = editorOpen ? Math.round(Math.min(w * 0.75, h * 0.45)) : h;
  const stage = isBeside ? rect(0, 0, w - wide, h) : rect(0, 0, w, high);
  const editor = isBeside ? rect(w - wide, 0, wide, h) : rect(0, high, w, h - high);
  return { stage, editor, chat: null, clear: stage };
}
