import { Button, Panel, Status } from "@kb.ui/react";
import {
  type CSSProperties,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { StudioClient } from "../ipc/client";
import { ActionTooltip } from "../ui/ActionTooltip";
import { useMotionPreference } from "../ui/motionPreference";
import { DEFAULT_SCHEME_ID, EMPTY_SCHEME_ID, type SchemeId, schemeToCssVars } from "../ui/schemes";
import { readStored, writeStored } from "../ui/storage";
import { useExit } from "../ui/useExit";
import { ActivityRail, type RailAgent, TOOL_LABELS } from "./ActivityRail";
import { ActivityStrip, activityRows, streamStatusLabel } from "./ActivityStrip";
import { StatusBar } from "./StatusBar";
import { TopBar, type TopBarProps } from "./TopBar";
import type { Fill } from "./fill";
import { Icon } from "./icons";
import {
  CHAT_MIN_PX,
  DEFAULT_WIDTHS,
  DOCK_MIN_PX,
  DRAWER_MIN_PX,
  DRAWER_NARROW_PX,
  type PaneId,
  RAIL_PX,
  parseWidths,
  resolveWidths,
} from "./layout";
import { useFill } from "./useFill";
import { DOCK_ID, DRAWER_ID, handleId, useViewportWidth } from "./useWorkspaceLayout";

const WIDTHS_KEY = "cartridge.ui.widths";

export interface WorkbenchShellProps extends Omit<TopBarProps, "onAgents"> {
  readonly client: StudioClient;
  readonly schemeId?: SchemeId;
  readonly agent?: RailAgent;
  readonly pendingCount?: number;
  readonly atLibrary?: boolean;
  /** Centre of the window. It stays mounted whatever the side panes do. */
  readonly centre?: ReactNode;
  readonly drawer?: ReactNode;
  readonly emulator?: ReactNode;
  /** Whether the drawer fills the window, with the centre floating over it. */
  readonly full?: boolean;
  /** Tells what is in the drawer how it is laid out then. */
  readonly fill?: Fill;
}

/** Pane widths live here, so a drag never re-renders the chat or the game. */
function usePaneWidths() {
  const [widths, setWidths] = useState(() => parseWidths(readStored(WIDTHS_KEY)));
  useEffect(() => writeStored(WIDTHS_KEY, JSON.stringify(widths)), [widths]);
  return {
    widthOf: (pane: PaneId) => widths[pane] ?? DEFAULT_WIDTHS[pane],
    setWidth: (pane: PaneId, px: number | undefined) =>
      setWidths((prev) => ({ ...prev, [pane]: px })),
  };
}

export function WorkbenchShell(props: WorkbenchShellProps) {
  const { client, state, layout, schemeId, agent, pendingCount = 0, atLibrary = false } = props;
  const { centre, drawer, emulator, full = false, fill } = props;
  const [activityOpen, setActivityOpen] = useState(false);
  const activityId = useId();
  const activityRef = useRef<HTMLElement>(null);
  const activityShown = useExit(activityOpen, activityRef);
  const motion = useMotionPreference();
  const { widthOf, setWidth } = usePaneWidths();
  const viewport = useViewportWidth();

  const ready = state.connection.status === "ready" ? state.connection : null;
  const scheme: SchemeId = ready ? (schemeId ?? DEFAULT_SCHEME_ID) : EMPTY_SCHEME_ID;
  const schemeVars: CSSProperties = schemeToCssVars(scheme);
  // Dialogs, lists and menus mount outside the shell, and have the project's colour too.
  useLayoutEffect(() => {
    for (const [name, value] of Object.entries(schemeToCssVars(scheme)))
      document.documentElement.style.setProperty(name, value);
  }, [scheme]);
  const stream = streamStatusLabel(state);
  const events = activityRows(state).length;

  const { wide, tool } = layout;
  const drawerOpen = ready !== null && layout.drawerOpen;
  const dockOpen = ready !== null && layout.dockOpen;
  const available = viewport - RAIL_PX;
  const want = {
    drawer: drawerOpen ? widthOf(tool) : null,
    dock: dockOpen ? widthOf("dock") : null,
  };
  const fitted = resolveWidths(available, want);
  // A closed pane keeps the width it opens at, so it slides whole instead of being squeezed.
  const paneStyle = (pane: "drawer" | "dock", wanted: PaneId) => {
    const width = resolveWidths(available, { ...want, [pane]: widthOf(wanted) })[pane];
    return { "--ws-pane-width": `${width}px` } as CSSProperties;
  };
  const inPlace = wide
    ? { rest: fitted.drawer || widthOf(tool), edges: 0 }
    : { rest: Math.min(DRAWER_NARROW_PX, available), edges: 2 };
  // One pixel more for the handle between them.
  const beside = (px: number) => (wide && px > 0 ? px + 1 : 0);
  const [left, right] = [beside(fitted.drawer), beside(fitted.dock)];
  useFill({ fill, full, ...inPlace, open: drawerOpen, left, right });
  const percent = (px: number) => (px / available) * 100;
  const pixels = (pct: number) => Math.round((pct / 100) * available);

  return (
    <div
      className="ws-shell crt-voice-reads"
      data-theme="dark"
      data-motion={motion.reduced ? "reduced" : "auto"}
      data-kb-surface="flat"
      data-scheme={scheme}
      data-wide={wide}
      style={schemeVars}
    >
      <TopBar
        {...props}
        // Covered, the game is as good as hidden.
        layout={full ? { ...layout, dockOpen: false } : layout}
        onAgents={agent?.onOpen}
      />

      <div className="ws-main">
        <ActivityRail
          layout={layout}
          ready={ready !== null}
          pendingCount={pendingCount}
          atLibrary={atLibrary}
          onLibrary={props.onLibrary}
          agent={agent}
        />
        <Panel.Group direction="row" className="ws-panes">
          <Panel
            // Panel only draws a section, so the landmark role is set here.
            role="complementary"
            tone="quiet"
            id={DRAWER_ID}
            className="ws-pane ws-drawer"
            aria-label={`${TOOL_LABELS[tool]} panel`}
            tabIndex={-1}
            hidden={!drawerOpen}
            inert={!drawerOpen}
            style={paneStyle("drawer", tool)}
          >
            <div className="ws-pane-head">
              <h2 className="crt-voice-names">{TOOL_LABELS[tool]}</h2>
              <ActionTooltip label="Close side panel" shortcut="⌘B">
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label="Close side panel"
                  onClick={layout.closeDrawer}
                >
                  <Icon name="close" size={14} />
                </Button>
              </ActionTooltip>
            </div>
            <div className="ws-pane-body">{drawer}</div>
          </Panel>
          {wide && drawerOpen && (
            <Panel.Handle
              id={handleId(DRAWER_ID)}
              aria-label="Resize side panel"
              inert={full}
              className="ws-handle"
              size={percent(fitted.drawer)}
              min={percent(DRAWER_MIN_PX)}
              max={percent(available - CHAT_MIN_PX - fitted.dock)}
              step={2}
              onSizeChange={(pct) => setWidth(tool, pixels(pct))}
              onDoubleClick={() => setWidth(tool, undefined)}
            />
          )}
          <Panel role="presentation" tone="quiet" className="ws-pane ws-centre">
            {centre}
          </Panel>
          {wide && dockOpen && (
            <Panel.Handle
              id={handleId(DOCK_ID)}
              aria-label="Resize emulator"
              inert={full}
              className="ws-handle"
              size={percent(available - fitted.drawer - fitted.dock)}
              min={percent(CHAT_MIN_PX)}
              max={percent(available - fitted.drawer - DOCK_MIN_PX)}
              step={2}
              onSizeChange={(pct) => setWidth("dock", available - fitted.drawer - pixels(pct))}
              onDoubleClick={() => setWidth("dock", undefined)}
            />
          )}
          <Panel
            role="complementary"
            tone="quiet"
            id={DOCK_ID}
            className="ws-pane ws-dock"
            aria-label="Emulator"
            tabIndex={-1}
            hidden={!dockOpen}
            inert={full}
            style={paneStyle("dock", "dock")}
          >
            {emulator}
          </Panel>
        </Panel.Group>
      </div>

      <section
        ref={activityRef}
        id={activityId}
        className="ws-activity"
        aria-label="Activity log"
        hidden={!activityOpen}
      >
        {activityShown && <ActivityStrip client={client} state={state} />}
      </section>
      <StatusBar
        profileId={ready ? ready.profileId : undefined}
        capabilities={ready?.project.capabilities}
        motion={motion}
      >
        <Button
          variant="ghost"
          size="sm"
          aria-expanded={activityOpen}
          aria-controls={activityId}
          onClick={() => setActivityOpen((open) => !open)}
        >
          Activity{events > 0 && ` (${events})`}
        </Button>
        <Status tone={stream.tone} appearance="chip" compact live>
          {stream.text}
        </Status>
      </StatusBar>
    </div>
  );
}
