import { FLOAT_GAP as GAP } from "../shell/layout";
import type { Rect } from "./camera";

/** From this width the editor stands beside the map, and below it under the map. */
export const BESIDE_PX = 640;
const [EDITOR_MIN, EDITOR_MAX] = [328, 440];
const MAP_ROOM = 480;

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

/** With a `chat` the map fills the window, and is under everything that floats on it. */
export function mapLayout(w: number, h: number, chat: Rect | null, editorOpen: boolean): MapLayout {
  // Beside the chat, it is narrow until the map has enough of the window as well.
  const wanted = chat ? w - chat.x - chat.w - MAP_ROOM : w * 0.45;
  const wide = editorOpen ? Math.round(Math.min(EDITOR_MAX, Math.max(EDITOR_MIN, wanted))) : 0;
  if (chat) {
    const stage = rect(0, 0, w, h);
    const right = chat.x + chat.w + GAP;
    if (editorOpen && w < right + EDITOR_MIN + GAP) {
      // Too narrow for the two side by side, so the editor is between the map and the chat.
      const top = Math.round(chat.y / 2);
      const editor = rect(GAP, top, w - 2 * GAP, chat.y - GAP - top);
      return { stage, editor, chat, clear: rect(0, 0, w, top - GAP) };
    }
    const taken = editorOpen ? wide + 2 * GAP : 0;
    const editor = rect(w - wide - (editorOpen ? GAP : 0), GAP, wide, h - 2 * GAP);
    const above = rect(0, 0, w - taken, chat.y - GAP);
    const besideChat = rect(right, 0, w - taken - right, h);
    const clear = above.w * above.h > besideChat.w * besideChat.h ? above : besideChat;
    return { stage, editor, chat, clear };
  }
  const isBeside = w >= BESIDE_PX;
  const high = editorOpen ? Math.round(Math.min(w * 0.75, h * 0.45)) : h;
  const stage = isBeside ? rect(0, 0, w - wide, h) : rect(0, 0, w, high);
  const editor = isBeside ? rect(w - wide, 0, wide, h) : rect(0, high, w, h - high);
  return { stage, editor, chat: null, clear: stage };
}
