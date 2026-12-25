import { useLayoutEffect, useRef } from "react";
import type { Fill } from "./fill";
import { floatingChat } from "./layout";
import { DOCK_ID, DRAWER_ID, handleId } from "./useWorkspaceLayout";

export interface FillRequest {
  readonly fill: Fill | undefined;
  readonly full: boolean;
  /** How wide the side panel is in its own place, and what its borders take of that. */
  readonly rest: number;
  readonly edges: number;
}

const SIDES = [
  ["left", "x"],
  ["top", "y"],
  ["width", "w"],
  ["height", "h"],
] as const;
const byId = (id: string) => document.getElementById(id);

/** Puts the panel over the others, and the chat over the panel. Nothing moves in the page. */
function place(space: HTMLElement, { fill, full, rest, edges }: FillRequest) {
  const chat = space.querySelector<HTMLElement>(":scope > .ws-centre");
  space.toggleAttribute("data-filled", full);
  const float = full ? floatingChat(space.clientWidth, space.clientHeight) : null;
  if (chat) for (const [name, side] of SIDES) chat.style[name] = float ? `${float[side]}px` : "";
  if (!float) return fill?.set(null);
  fill?.set({ rest: rest - edges, wide: space.clientWidth - edges, float, space });
}

/** Lets the side panel fill the window while `full`, whatever is in it. */
export function useFill({ fill, full, rest, edges }: FillRequest): void {
  const latest = useRef<FillRequest>({ fill, full, rest, edges });
  useLayoutEffect(() => {
    const space = byId(DRAWER_ID)?.parentElement;
    latest.current = { fill, full, rest, edges };
    if (space) place(space, latest.current);
  }, [fill, full, rest, edges]);
  useLayoutEffect(() => {
    const space = byId(DRAWER_ID)?.parentElement;
    if (!space || typeof ResizeObserver === "undefined") return;
    const sizes = new ResizeObserver(() => latest.current.full && place(space, latest.current));
    sizes.observe(space);
    return () => sizes.disconnect();
  }, []);
  // What is covered can't be used, so it must not keep the focus either.
  useLayoutEffect(() => {
    if (!full) return;
    const covered = [DOCK_ID, handleId(DRAWER_ID), handleId(DOCK_ID)].map(byId);
    if (covered.some((el) => el?.contains(document.activeElement))) byId(DRAWER_ID)?.focus();
  }, [full]);
}
