import { type RefObject, useEffect, useId, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { type EntitySchema, parseEntitySearchResponse, parseErrorPayload } from "../ipc/contracts";
import type { EntitySelection, StudioState } from "../state/studioStore";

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

interface PaletteHit {
  readonly schemaId: string;
  readonly schemaLabel: string;
  readonly entityId: string;
  readonly label: string;
}

type SearchState =
  | { readonly status: "idle" }
  | { readonly status: "searching" }
  | { readonly status: "ready"; readonly hits: readonly PaletteHit[] }
  | { readonly status: "error"; readonly message: string };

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
  const [searchState, setSearchState] = useState<SearchState>({ status: "idle" });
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

  useEffect(() => {
    if (!open) return;
    if (!projectId || schemas.length === 0) {
      setSearchState({ status: "ready", hits: [] });
      return;
    }

    let cancelled = false;
    setSearchState({ status: "searching" });

    const timer = setTimeout(() => {
      void (async () => {
        try {
          const hits: PaletteHit[] = [];
          for (const schema of schemas) {
            const raw = await client.invokeCommand("entity_search", {
              project_id: projectId,
              schema_id: schema.id,
              query,
              limit: 20,
            });
            if (cancelled) return;
            const parsed = parseEntitySearchResponse(raw);
            if (!parsed.ok) {
              setSearchState({ status: "error", message: parsed.error });
              return;
            }
            for (const item of parsed.value.items) {
              hits.push({
                schemaId: schema.id,
                schemaLabel: schema.label,
                entityId: item.id,
                label: item.label,
              });
            }
          }
          if (!cancelled) {
            setSearchState({ status: "ready", hits });
            setActiveIndex(0);
          }
        } catch (err) {
          if (!cancelled) {
            setSearchState({ status: "error", message: parseErrorPayload(err).message });
          }
        }
      })();
    }, debounceMs);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [open, projectId, schemas, query, client, debounceMs]);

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

  if (!open) return null;

  const chooseHit = (hit: PaletteHit) => {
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
      className="wb-palette-backdrop"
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
        aria-label="Command palette"
        onKeyDown={handleDialogKeyDown}
      >
        <input
          ref={inputRef}
          type="search"
          role="combobox"
          aria-label="Search entities"
          aria-expanded="true"
          aria-controls={listboxId}
          aria-activedescendant={activeOptionId}
          className="wb-palette-input"
          placeholder="Jump to entity by label or ID..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={handleInputKeyDown}
        />
        <ul id={listboxId} aria-label="Matching entities" className="wb-palette-list">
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
              {schemas.length === 0
                ? "No entity schemas available (Layer 1 mode)."
                : "No matching entities."}
            </li>
          )}
          {hits.map((hit, idx) => (
            <li key={`${hit.schemaId}:${hit.entityId}`}>
              <button
                type="button"
                id={`${listboxId}-${idx}`}
                data-active={idx === activeIndex ? "true" : undefined}
                aria-current={idx === activeIndex ? "true" : undefined}
                className="wb-palette-option"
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
      </dialog>
    </div>
  );
}
