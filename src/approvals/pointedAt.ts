import { type FocusEvent, type PointerEvent, type RefObject, useEffect } from "react";

/** Someone in a suggestion. Without a person it is all of it. */
export interface Pointed {
  readonly proposalId: string;
  readonly person?: string | undefined;
}
type From = "card" | "map";
const NOBODY: readonly Pointed[] = [];

/** Who is pointed at on a card and on the map. Each lights them in the other, without React. */
function createPointedAt() {
  const now = { card: NOBODY, map: NOBODY };
  const listeners = new Set<() => void>();
  return {
    get: (from: From): readonly Pointed[] => now[from],
    set(from: From, next: readonly Pointed[]) {
      const isSame = (a: Pointed, i: number) =>
        a.proposalId === next[i]?.proposalId && a.person === next[i]?.person;
      if (now[from].length === next.length && now[from].every(isSame)) return;
      now[from] = next;
      for (const listener of listeners) listener();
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
        !hidden && people.some(({ person }) => person === dataset.person);
      for (const part of parts) part.toggleAttribute("data-lit", isMeant(part));
      // Someone who isn't on it, as they are folded away, is still in it.
      card.current?.toggleAttribute("data-lit", people.length > 0 && !parts.some(isMeant));
    };
    light();
    const unsubscribe = pointedAt.subscribe(light);
    return () => {
      unsubscribe();
      if (pointedAt.get("card")[0]?.proposalId === proposalId) pointedAt.set("card", NOBODY);
    };
  }, [card, proposalId, isHidden]);
  const point = ({ target }: PointerEvent | FocusEvent) => {
    const part = target instanceof Element ? target.closest<HTMLElement>("[data-person]") : null;
    pointedAt.set("card", [{ proposalId, person: part?.dataset.person }]);
  };
  const leave = () => pointedAt.set("card", NOBODY);
  return { onPointerOver: point, onFocus: point, onPointerLeave: leave, onBlur: leave };
}
