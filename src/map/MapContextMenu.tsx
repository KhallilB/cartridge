import { Menu } from "@kb.ui/react";
import { type RefObject, useLayoutEffect, useRef } from "react";
import { isDialogOpen } from "../shell/useShortcuts";
import type { MapMark } from "./look";

export interface MapMenuTarget {
  readonly mark: MapMark;
  readonly x: number;
  readonly y: number;
  readonly opener: HTMLElement | null;
}

export interface MapContextMenuProps {
  readonly target: MapMenuTarget | null;
  readonly onClose: () => void;
  readonly onAskAbout: (mark: MapMark) => void;
  /** Takes focus after closing when "Ask about this" was chosen and no dialog opened. */
  readonly focusTarget?: RefObject<HTMLElement | null>;
}

/** Context menu for a person or mark on the map, anchored at pointer or mark coordinates. */
export function MapContextMenu({ target, onClose, onAskAbout, focusTarget }: MapContextMenuProps) {
  const chosen = useRef(false);
  const opener = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (!target) return;
    chosen.current = false;
    opener.current = target.opener;
  }, [target]);
  return (
    <Menu
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Menu.Trigger
        aria-hidden="true"
        tabIndex={-1}
        className="crt-map-menu-anchor"
        style={{ left: target?.x ?? 0, top: target?.y ?? 0 }}
      />
      <Menu.Content
        align="start"
        side="bottom"
        className="crt-voice-reads"
        data-theme="dark"
        finalFocus={() => {
          if (chosen.current) {
            if (isDialogOpen()) return false;
            return focusTarget?.current ?? false;
          }
          const back = opener.current;
          return back?.isConnected ? back : true;
        }}
      >
        <Menu.Item
          onClick={() => {
            if (!target) return;
            chosen.current = true;
            const { mark } = target;
            onClose();
            onAskAbout(mark);
          }}
        >
          Ask about this
        </Menu.Item>
      </Menu.Content>
    </Menu>
  );
}
