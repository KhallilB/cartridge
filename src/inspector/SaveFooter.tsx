import { Button } from "@kb.ui/react";
import { type ReactNode, type RefObject, useEffect } from "react";
import { count } from "../approvals/model";
import { ActionTooltip } from "../ui/ActionTooltip";

export interface SaveFooterProps {
  /** Why it wasn't saved, or can't be. */
  readonly notice: ReactNode;
  readonly changes: number;
  /** True while a newer version is being read. */
  readonly refreshing: boolean;
  readonly saving: boolean;
  readonly locked: boolean;
  readonly canSave: boolean;
  /** Takes the focus once Discard and Save are gone. */
  readonly statusRef: RefObject<HTMLOutputElement | null>;
  readonly onDiscard: () => void;
}

/** The end of a form with changes to a record: how many there are, and what to do with them. */
export function SaveFooter(p: SaveFooterProps) {
  const { changes, saving, locked, statusRef } = p;
  const canDecide = changes > 0 || saving;

  // Discard and Save go away once pressed, which would drop keyboard focus out of the panel.
  useEffect(() => {
    if (!canDecide) return;
    return () => {
      if (document.activeElement === document.body)
        statusRef.current?.focus({ preventScroll: true });
    };
  }, [canDecide, statusRef]);

  return (
    <div className="crt-inspector-foot">
      {p.notice}
      <div className="crt-inspector-bar">
        <output ref={statusRef} tabIndex={-1} className="wb-palette-meta">
          {p.refreshing
            ? "Updating…"
            : changes > 0
              ? `${count(changes, "change")}, not saved`
              : "No changes"}
        </output>
        {canDecide && (
          <div className="crt-inspector-buttons">
            <ActionTooltip label="Discard unsaved changes">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={locked}
                onClick={p.onDiscard}
              >
                Discard
              </Button>
            </ActionTooltip>
            <ActionTooltip label="Save changes">
              <Button
                type="submit"
                variant="primary"
                size="sm"
                loading={saving}
                disabled={!p.canSave || locked}
              >
                Save
              </Button>
            </ActionTooltip>
          </div>
        )}
      </div>
    </div>
  );
}
