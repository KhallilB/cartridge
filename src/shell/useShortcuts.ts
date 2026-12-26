import { useEffect, useRef } from "react";

export interface Shortcuts {
  readonly onPalette: () => void;
  readonly onDrawer: () => void;
  readonly onDock: () => void;
  /** Fills the window with a panel, or goes back. Returns whether there was one to fill it with. */
  readonly onFill: () => boolean;
  /** Returns whether it closed something. */
  readonly onEscape: () => boolean;
}

const isMac = /mac|darwin/i.test(navigator.userAgent);
/** Ctrl+B, E and K move the caret in macOS text fields, so only Cmd counts there. */
const isMod = (e: KeyboardEvent) => e.metaKey || (!isMac && e.ctrlKey);

const DIALOG =
  "dialog[open]:not([inert] *), [role='dialog']:not([class*='toast']), [role='alertdialog']";
// A select that had focus keeps its closed list in the page, hidden.
const POPUP = `${DIALOG}, :is([role='menu'], [role='listbox']):not([hidden] *, [inert] *)`;
export const isPopupOpen = () => document.querySelector(POPUP) !== null;
export const isDialogOpen = () => document.querySelector(DIALOG) !== null;

/** Where a plain letter means something else: typing, the game, or a choice in a list. */
const TAKES_LETTERS = `input, textarea, select, [contenteditable]:not([contenteditable='false']),
  [role='application'], [role='textbox'], [role='combobox'], [role='listbox'], [role='menu'],
  [role='dialog'], [role='alertdialog']`;
const takesLetters = ({ target }: Event) =>
  target instanceof Element && target.closest(TAKES_LETTERS) !== null;

/** Whether an input method uses this key. WebKit ends composing just before its last key. */
export const isComposing = (e: KeyboardEvent) => e.isComposing || e.keyCode === 229;

/** Workbench-wide keys. Cmd+R stays with the emulator, which owns loading a build. */
export function useShortcuts(shortcuts: Shortcuts): void {
  const latest = useRef(shortcuts);
  latest.current = shortcuts;

  useEffect(() => {
    // A popup that closes on this same Escape is gone by the bubble phase.
    let popupWasOpen = false;
    const onCapture = (e: KeyboardEvent) => {
      if (e.key === "Escape") popupWasOpen = isPopupOpen();
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const inGame = e.target instanceof Element && e.target.closest("[role='application']");
      if (e.defaultPrevented || popupWasOpen || inGame) return;
      // Held down, it has done its one step, and must not go on to stop the agent.
      if (e.repeat || latest.current.onEscape()) e.preventDefault();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      const isPlain = !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.repeat;
      if (isPlain && e.key.toLowerCase() === "f") {
        if (e.defaultPrevented || isComposing(e) || takesLetters(e) || isPopupOpen()) return;
        if (latest.current.onFill()) e.preventDefault();
        return;
      }
      if (!isMod(e) || e.shiftKey || e.altKey) return;
      const { onPalette, onDrawer, onDock } = latest.current;
      const key = e.key.toLowerCase();
      if (key === "k") {
        e.preventDefault();
        if (!e.repeat) onPalette();
        return;
      }
      const toggle = { b: onDrawer, e: onDock }[key];
      if (!toggle) return;
      e.preventDefault();
      if (!e.repeat && !isDialogOpen()) toggle();
    };
    window.addEventListener("keydown", onCapture, { capture: true });
    // Ahead of the emulator's window listener, or closing a panel would also stop the agent.
    document.addEventListener("keydown", onEscape);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onCapture, { capture: true });
      document.removeEventListener("keydown", onEscape);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);
}
