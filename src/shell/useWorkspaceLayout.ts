import {
  type RefObject,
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

export interface OpenOptions {
  /** Moves the keyboard into the drawer, for jumps made from somewhere else. */
  readonly focus?: boolean;
  /** Runs once it opens, which can take an answer about unsaved changes. */
  readonly onShow?: () => void;
}

export interface WorkspaceLayout {
  readonly wide: boolean;
  /** The tool the drawer shows, or showed last. */
  readonly tool: ToolId;
  readonly drawerOpen: boolean;
  readonly dockOpen: boolean;
  openTool(tool: ToolId, options?: OpenOptions): void;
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
 * True while the keyboard is in use inside the drawer. A mouse click on a button doesn't count, nor
 * does what only holds the focus, like the drawer itself or a `data-focus-rest`.
 * A text box always does: WebKit drops `:focus-visible` while another window is active.
 */
export const isKeyboardInDrawer = () => {
  const focused = document.activeElement;
  const typing = `#${DRAWER_ID} :focus-visible:not([data-focus-rest]), #${DRAWER_ID} :read-write`;
  return focused?.matches(typing) || isInDrawerPopup(focused);
};

const isUsable = (opener: HTMLElement | null) =>
  opener?.isConnected && !opener.closest("[hidden], [inert]");

/** Hiding a pane would drop the focus inside it or on its resize handle, so hand it back. */
function returnFocus(paneId: string, opener: HTMLElement | null, fallbackId: string) {
  const losing = [paneId, handleId(paneId)].some((id) =>
    document.getElementById(id)?.contains(document.activeElement),
  );
  if (!losing) return;
  (isUsable(opener) ? opener : document.getElementById(fallbackId))?.focus();
}

/** Runs `run` once `tool` may go from view. `focusAfter` takes the focus if it had to ask. */
export type LeaveTool = (
  tool: ToolId,
  run: () => void,
  focusAfter: RefObject<HTMLElement | null>,
) => void;

export function useWorkspaceLayout(onLeave: LeaveTool = (_, run) => run()): WorkspaceLayout {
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
  const latest = useRef({ panes, onLeave });
  latest.current = { panes, onLeave };
  const leaveTool = useCallback((run: () => void, focused: () => HTMLElement | null) => {
    const { panes, onLeave } = latest.current;
    if (!panes.drawer) return run();
    const focusAfter = {
      get current() {
        return focused();
      },
    };
    onLeave(panes.tool, run, focusAfter);
  }, []);

  // A narrower window can hide the dock without anyone closing it.
  useLayoutEffect(() => {
    if (!dockOpen) returnFocus(DOCK_ID, dockOpener.current, DOCK_TOGGLE_ID);
  }, [dockOpen]);

  const openTool = useCallback(
    (next: ToolId, { focus = false, onShow }: OpenOptions = {}) => {
      const from = focusedElement();
      const isTool = latest.current.panes.tool === next;
      // What had focus in another tool goes away with it.
      const moves = focus || !wide || (!isTool && Boolean(from?.closest(`#${DRAWER_ID}`)));
      const show = () => {
        if (!from?.closest(`#${DRAWER_ID}`)) drawerOpener.current = from;
        setPanes((prev) => ({ ...prev, tool: next, drawer: true, dockNarrow: false }));
        if (moves) setFocusRequest({ paneId: DRAWER_ID });
        onShow?.();
      };
      if (isTool) return show();
      // What had focus may have been in the tool that is gone.
      const stays = () => !moves && isUsable(from);
      leaveTool(show, () => (stays() ? from : document.getElementById(DRAWER_ID)));
    },
    [wide, leaveTool],
  );

  const closeDrawer = useCallback(() => {
    const [opener, railButton] = [drawerOpener.current, railButtonId(tool)];
    const close = () => {
      returnFocus(DRAWER_ID, opener, railButton);
      setPanes((prev) => ({ ...prev, drawer: false }));
    };
    leaveTool(close, () => (isUsable(opener) ? opener : document.getElementById(railButton)));
  }, [tool, leaveTool]);

  const setDock = useCallback(
    (open: boolean) => {
      if (!open) returnFocus(DOCK_ID, dockOpener.current, DOCK_TOGGLE_ID);
      const from = focusedElement();
      if (wide) {
        if (open) dockOpener.current = from;
        writeStored(DOCK_KEY, open ? "open" : "closed");
        setPanes((prev) => ({ ...prev, dockWide: open }));
        return;
      }
      if (!open) return setPanes((prev) => ({ ...prev, dockNarrow: false }));
      const show = () => {
        dockOpener.current = from;
        setPanes((prev) => ({ ...prev, dockNarrow: true, drawer: false }));
        setFocusRequest({ paneId: DOCK_ID });
      };
      leaveTool(show, () => document.getElementById(DOCK_ID));
    },
    [wide, leaveTool],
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
