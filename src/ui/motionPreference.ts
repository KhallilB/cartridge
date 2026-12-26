import { useLayoutEffect, useState, useSyncExternalStore } from "react";

const key = "cartridge.ui.motion";
type Preference = "auto" | "reduced";

function readPreference(): Preference {
  try {
    return localStorage.getItem(key) === "reduced" ? "reduced" : "auto";
  } catch {
    return "auto";
  }
}

const query = "(prefers-reduced-motion: reduce)";
function systemReduced() {
  return window.matchMedia?.(query).matches ?? false;
}
function subscribe(listener: () => void) {
  const media = window.matchMedia?.(query);
  media?.addEventListener("change", listener);
  return () => media?.removeEventListener("change", listener);
}

/** What the stylesheets go by, which already counts the system setting. */
export function prefersReducedMotion() {
  const { motion } = document.documentElement.dataset;
  return motion === undefined ? systemReduced() : motion === "reduced";
}

export function useMotionPreference() {
  const [preference, setPreference] = useState(readPreference);
  const system = useSyncExternalStore(subscribe, systemReduced);
  function toggle() {
    const next = preference === "auto" ? "reduced" : "auto";
    setPreference(next);
    try {
      localStorage.setItem(key, next);
    } catch {
      // Keep the override for this session when storage is unavailable.
    }
  }
  const reduced = system || preference === "reduced";
  useLayoutEffect(() => {
    document.documentElement.dataset.motion = reduced ? "reduced" : "auto";
  }, [reduced]);
  return { reduced, system, toggle };
}

function subscribeToEither(listener: () => void) {
  const stop = subscribe(listener);
  const root = new MutationObserver(listener);
  root.observe(document.documentElement, { attributeFilter: ["data-motion"] });
  return () => {
    stop();
    root.disconnect();
  };
}

/** Says when it gets reduced, for what is moving by then. Returns what stops that. */
export const watchReducedMotion = (listener: () => void) =>
  subscribeToEither(() => prefersReducedMotion() && listener());

/** For what is drawn by hand: also changes while something is already moving. */
export function useReducedMotion() {
  return useSyncExternalStore(subscribeToEither, prefersReducedMotion);
}
