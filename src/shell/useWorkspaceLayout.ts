import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { readStored, writeStored } from "../ui/storage";
import { type ToolId, WIDE_MIN_PX } from "./layout";

const DOCK_KEY = "cartridge.ui.dock";
export const DRAWER_ID = "ws-drawer";
export const DOCK_ID = "ws-dock";
export const DOCK_TOGGLE_ID = "ws-dock-toggle";
export const handleId = (paneId: string) => `${paneId}-handle`;
export const railButtonId = (tool: ToolId) => `ws-rail-${tool}`;

interface PaneState {
  readonly tool: ToolId;
  readonly drawer: boolean;
  /** Remembered between launches. */
  readonly dockWide: boolean;
  /** Below the wide breakpoint the dock covers the chat, so it starts closed. */
  readonly dockNarrow: boolean;
}

export interface WorkspaceLayout {
  readonly wide: boolean;
  /** The tool the drawer shows, or showed last. */
  readonly tool: ToolId;
  readonly drawerOpen: boolean;
  readonly dockOpen: boolean;
  /** `focus` moves the keyboard into the drawer, for jumps made from somewhere else. */
  openTool(tool: ToolId, options?: { readonly focus?: boolean }): void;
  toggleTool(tool: ToolId): void;
  toggleDrawer(): void;
  closeDrawer(): void;
  toggleDock(): void;
  openDock(): void;
  /** Whether `closeTop` has a pane to close. */
  readonly canCloseTop: boolean;
  /** Closes the topmost pane Escape may close; false when there was none. */
  closeTop(): boolean;
}

function onResize(listener: () => void) {
  window.addEventListener("resize", listener);
  return () => window.removeEventListener("resize", listener);
}
export const useViewportWidth = () => useSyncExternalStore(onResize, () => window.innerWidth);

const focusedElement = () =>
  document.activeElement instanceof HTMLElement && document.activeElement !== document.body
    ? document.activeElement
    : null;

/** Whether this is in a list or picture grid that the drawer opened over the page. */
function isInDrawerPopup(focused: Element | null): boolean {
  if (!focused || focused.closest(`#${DRAWER_ID}`)) return false;
  const openers = document.querySelectorAll(`#${DRAWER_ID} [aria-expanded="true"][aria-controls]`);
  return [...openers].some((opener) =>
    document.getElementById(opener.getAttribute("aria-controls") ?? "")?.contains(focused),
  );
}

/**
 * True while the keyboard is in use inside the drawer. A mouse click on a button doesn't count.
 * A text box always does: WebKit drops `:focus-visible` while another window is active.
 */
export const isKeyboardInDrawer = () => {
  const focused = document.activeElement;
  const typing = `#${DRAWER_ID} :focus-visible, #${DRAWER_ID} :read-write`;
  return focused?.matches(typing) || isInDrawerPopup(focused);
};

/** Hiding a pane would drop the focus inside it or on its resize handle, so hand it back. */
function returnFocus(paneId: string, opener: HTMLElement | null, fallbackId: string) {
  const losing = [paneId, handleId(paneId)].some((id) =>
    document.getElementById(id)?.contains(document.activeElement),
  );
  if (!losing) return;
  const usable = opener?.isConnected && !opener.closest("[hidden], [inert]");
  (usable ? opener : document.getElementById(fallbackId))?.focus();
}

export function useWorkspaceLayout(): WorkspaceLayout {
  const wide = useSyncExternalStore(onResize, () => window.innerWidth >= WIDE_MIN_PX);
  const [panes, setPanes] = useState<PaneState>(() => ({
    tool: "entities",
    drawer: false,
    dockWide: readStored(DOCK_KEY) !== "closed",
    dockNarrow: false,
  }));
  const [focusRequest, setFocusRequest] = useState<{ readonly paneId: string } | null>(null);
  const drawerOpener = useRef<HTMLElement | null>(null);
  const dockOpener = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (focusRequest) document.getElementById(focusRequest.paneId)?.focus();
  }, [focusRequest]);

  const { tool, drawer: drawerOpen } = panes;
  const dockOpen = wide ? panes.dockWide : panes.dockNarrow;

  // A narrower window can hide the dock without anyone closing it.
  useLayoutEffect(() => {
    if (!dockOpen) returnFocus(DOCK_ID, dockOpener.current, DOCK_TOGGLE_ID);
  }, [dockOpen]);

  const openTool = useCallback(
    (next: ToolId, { focus = false }: { readonly focus?: boolean } = {}) => {
      const from = focusedElement();
      if (!from?.closest(`#${DRAWER_ID}`)) drawerOpener.current = from;
      setPanes((prev) => ({ ...prev, tool: next, drawer: true, dockNarrow: false }));
      if (focus || !wide) setFocusRequest({ paneId: DRAWER_ID });
    },
    [wide],
  );

  const closeDrawer = useCallback(() => {
    returnFocus(DRAWER_ID, drawerOpener.current, railButtonId(tool));
    setPanes((prev) => ({ ...prev, drawer: false }));
  }, [tool]);

  const setDock = useCallback(
    (open: boolean) => {
      if (open) dockOpener.current = focusedElement();
      else returnFocus(DOCK_ID, dockOpener.current, DOCK_TOGGLE_ID);
      if (wide) {
        writeStored(DOCK_KEY, open ? "open" : "closed");
        setPanes((prev) => ({ ...prev, dockWide: open }));
        return;
      }
      setPanes((prev) => ({ ...prev, dockNarrow: open, drawer: open ? false : prev.drawer }));
      if (open) setFocusRequest({ paneId: DOCK_ID });
    },
    [wide],
  );

  return useMemo(
    () => ({
      wide,
      tool,
      drawerOpen,
      dockOpen,
      openTool,
      closeDrawer,
      toggleTool: (next) => (drawerOpen && next === tool ? closeDrawer() : openTool(next)),
      toggleDrawer: () => (drawerOpen ? closeDrawer() : openTool(tool)),
      toggleDock: () => setDock(!dockOpen),
      openDock: () => {
        if (!dockOpen) setDock(true);
      },
      canCloseTop: drawerOpen || (!wide && dockOpen),
      closeTop: () => {
        if (!wide && dockOpen) setDock(false);
        else if (drawerOpen) closeDrawer();
        else return false;
        return true;
      },
    }),
    [closeDrawer, dockOpen, drawerOpen, openTool, setDock, tool, wide],
  );
}
