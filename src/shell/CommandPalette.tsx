import { type RefObject, useEffect, useId, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema } from "../ipc/contracts";
import type { EntitySelection, StudioState } from "../state/studioStore";
import { Glide } from "../ui/Glide";
import { useExit } from "../ui/useExit";
import { whyNoRecords } from "./capabilityCopy";
import { type EntityHit, useEntitySearch } from "./useEntitySearch";

const EMPTY_SCHEMAS: readonly EntitySchema[] = [];

export interface CommandPaletteProps {
  readonly open: boolean;
  readonly client: StudioClient;
  readonly state: StudioState;
  readonly onSelect: (selection: EntitySelection) => void;
  readonly onClose: () => void;
  /** Takes focus when the control that had it is gone after a pick. */
  readonly fallbackFocusRef?: RefObject<HTMLElement | null>;
  readonly debounceMs?: number;
}

export function CommandPalette({
  open,
  client,
  state,
  onSelect,
  onClose,
  fallbackFocusRef,
  debounceMs = 60,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const backdropRef = useRef<HTMLDivElement | null>(null);
  const present = useExit(open, backdropRef);
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const priorFocusRef = useRef<HTMLElement | null>(null);
  const listboxId = useId();

  const ready = state.connection.status === "ready" ? state.connection : null;
  const projectId = ready?.project.project.id ?? null;
  const schemas = ready?.schemas ?? EMPTY_SCHEMAS;

  useEffect(() => {
    if (open) {
      priorFocusRef.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setQuery("");
      setActiveIndex(0);
      inputRef.current?.focus();
    } else if (priorFocusRef.current) {
      const target = priorFocusRef.current;
      priorFocusRef.current = null;
      // A pick can close the panel that held focus, and an inert control refuses it.
      const closing = !target.isConnected || target.closest("[inert]");
      (closing ? (fallbackFocusRef?.current ?? target) : target).focus();
    }
  }, [open, fallbackFocusRef]);

  const searchState = useEntitySearch({
    client,
    projectId: present ? projectId : null,
    schemas,
    query,
    debounceMs,
  });

  const hits = searchState.status === "ready" ? searchState.hits : [];
  const activeHit = hits[activeIndex];
  const activeOptionId = activeHit ? `${listboxId}-${activeIndex}` : undefined;

  useEffect(() => {
    if (!open || !activeOptionId) return;
    const el = document.getElementById(activeOptionId);
    if (el && typeof el.scrollIntoView === "function") {
      el.scrollIntoView({ block: "nearest" });
    }
  }, [open, activeOptionId]);

  if (!present) return null;

  const chooseHit = (hit: EntityHit) => {
    onSelect({ schemaId: hit.schemaId, entityId: hit.entityId, label: hit.label });
    onClose();
  };

  const handleDialogKeyDown = (e: React.KeyboardEvent<HTMLDialogElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
      return;
    }
    if (e.key === "Tab" && dialogRef.current) {
      const focusables = Array.from(
        dialogRef.current.querySelectorAll<HTMLElement>(
          "input:not([disabled]), button:not([disabled]), [tabindex]:not([tabindex='-1'])",
        ),
      );
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (!first || !last) return;
      if (
        e.shiftKey &&
        (document.activeElement === first || !dialogRef.current.contains(document.activeElement))
      ) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
      return;
    }
    if (e.key === "ArrowDown" && hits.length > 0) {
      e.preventDefault();
      setActiveIndex((prev) => (prev + 1) % hits.length);
      return;
    }
    if (e.key === "ArrowUp" && hits.length > 0) {
      e.preventDefault();
      setActiveIndex((prev) => (prev - 1 + hits.length) % hits.length);
    }
  };

  const handleInputKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" && activeHit) {
      e.preventDefault();
      chooseHit(activeHit);
    }
  };

  return (
    <div
      ref={backdropRef}
      className="wb-palette-backdrop"
      inert={!open}
      role="presentation"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <dialog
        ref={dialogRef}
        open
        className="wb-palette"
        aria-modal="true"
        aria-label="Find a record"
        onKeyDown={handleDialogKeyDown}
      >
        <input
          ref={inputRef}
          type="search"
          role="combobox"
          aria-label="Search records"
          aria-expanded="true"
          aria-controls={listboxId}
          aria-activedescendant={activeOptionId}
          className="wb-palette-input"
          placeholder="Find a record by name or ID…"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActiveIndex(0);
          }}
          onKeyDown={handleInputKeyDown}
        />
        <div className="wb-palette-list crt-glides">
          <ul id={listboxId} aria-label="Matching records">
            {searchState.status === "searching" && (
              <li className="wb-empty" aria-live="polite">
                Searching…
              </li>
            )}
            {searchState.status === "error" && (
              <li className="wb-empty" role="alert">
                Search failed: {searchState.message}
              </li>
            )}
            {searchState.status === "ready" && hits.length === 0 && (
              <li className="wb-empty">
                {ready === null
                  ? "Open a game to search its records."
                  : schemas.length === 0
                    ? whyNoRecords(ready.project.capabilities)
                    : "No matching records."}
              </li>
            )}
            {hits.map((hit, idx) => (
              <li key={`${hit.schemaId}:${hit.entityId}`}>
                <button
                  type="button"
                  id={`${listboxId}-${idx}`}
                  data-active={idx === activeIndex ? "true" : undefined}
                  aria-current={idx === activeIndex ? "true" : undefined}
                  className="wb-palette-option crt-press"
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => chooseHit(hit)}
                >
                  <span>{hit.label}</span>
                  <span className="wb-palette-meta">
                    {hit.schemaLabel} · #{hit.entityId}
                  </span>
                </button>
              </li>
            ))}
          </ul>
          <Glide to="[data-active]" className="wb-palette-mark" />
        </div>
      </dialog>
    </div>
  );
}
