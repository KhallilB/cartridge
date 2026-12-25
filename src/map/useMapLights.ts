import { useEffect, useMemo } from "react";
import type { PreviewRecord } from "../outcome/model";
import { type Highlight, useHighlight } from "../outcome/useHighlight";
import { type MapStore, useMapState } from "./mapStore";
import { type Lit, lightsOf } from "./place";

const NO_LIGHTS: ReadonlyMap<string, Lit> = new Map();

/** Lights on the map what is pointed at here, and here what the map shows when they are there. */
export function useMapLights(store: MapStore, answer: PreviewRecord | undefined): Highlight {
  const own = useHighlight();
  const isPointed = useMapState(store, (state) => state.pointed);
  const lights = useMemo(() => (answer ? lightsOf(answer) : NO_LIGHTS), [answer]);
  const lit = [...lights].flatMap(([field, as]) => (own.has(field) ? [as] : [])).join();
  useEffect(() => {
    store.dispatch({ type: "light", lit: lit ? (lit.split(",") as Lit[]) : [] });
    return () => store.dispatch({ type: "light", lit: [] });
  }, [store, lit]);
  return { ...own, has: (field) => own.has(field) || (isPointed && lights.has(field)) };
}
