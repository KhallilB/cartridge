import { type FocusEvent, type PointerEvent, type RefObject, useEffect } from "react";

/** Someone in a suggestion. Without a person it is all of it. */
export interface Pointed {
  readonly proposalId: string;
  readonly person?: string | undefined;
}
/** A card has a pointer over it, or the keyboard in it. */
type From = "hover" | "focus" | "map";
const NOBODY: readonly Pointed[] = [];

/** Who is pointed at on a card and on the map. Each lights them in the other, without React. */
function createPointedAt() {
  const now = { hover: NOBODY, focus: NOBODY, map: NOBODY };
  const listeners = new Set<() => void>();
  return {
    /** The keyboard counts again once the pointer is on no card. */
    get: (on: "card" | "map"): readonly Pointed[] =>
      on === "map" ? now.map : now.hover.length > 0 ? now.hover : now.focus,
    set(from: From, next: readonly Pointed[]) {
      const isSame = (a: Pointed, i: number) =>
        a.proposalId === next[i]?.proposalId && a.person === next[i]?.person;
      if (now[from].length === next.length && now[from].every(isSame)) return;
      now[from] = next;
      for (const listener of listeners) listener();
    },
    /** Its card goes away, which tells of no pointer or keyboard leaving it. */
    forget(proposalId: string) {
      for (const from of ["hover", "focus"] as const)
        if (now[from][0]?.proposalId === proposalId) this.set(from, NOBODY);
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
/** There is one pointer, so there is one of these. Whoever set something takes it back. */
export const pointedAt = createPointedAt();

/** Tells whom a card is pointed at for, and lights whoever is pointed at on the map. */
export function usePointedCard(
  card: RefObject<HTMLElement | null>,
  proposalId: string,
  isHidden: boolean,
) {
  useEffect(() => {
    if (isHidden) return;
    const light = () => {
      const people = pointedAt.get("map").filter((each) => each.proposalId === proposalId);
      const parts = [...(card.current?.querySelectorAll<HTMLElement>("[data-person]") ?? [])];
      const isMeant = ({ dataset, hidden }: HTMLElement) =>
        !hidden && parts.length > 1 && people.some(({ person }) => person === dataset.person);
      for (const part of parts) part.toggleAttribute("data-lit", isMeant(part));
      // Someone who is folded away is still in it.
      card.current?.toggleAttribute("data-lit", people.length > 0 && !parts.some(isMeant));
    };
    light();
    const unsubscribe = pointedAt.subscribe(light);
    return () => {
      unsubscribe();
      pointedAt.forget(proposalId);
    };
  }, [card, proposalId, isHidden]);
  const point =
    (from: From) =>
    ({ target }: PointerEvent | FocusEvent) => {
      const part = target instanceof Element ? target.closest<HTMLElement>("[data-person]") : null;
      pointedAt.set(from, [{ proposalId, person: part?.dataset.person }]);
    };
  return {
    onPointerOver: point("hover"),
    onPointerLeave: () => pointedAt.set("hover", NOBODY),
    onFocus: point("focus"),
    onBlur: () => pointedAt.set("focus", NOBODY),
  };
}
