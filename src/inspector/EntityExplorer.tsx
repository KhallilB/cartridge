import { Button, Input, Select } from "@kb.ui/react";
import { useEffect, useState } from "react";
import type { StudioClient } from "../ipc/client";
import {
  type EntitySchema,
  type EntitySummary,
  parseEntitySearchResponse,
  parseErrorPayload,
} from "../ipc/contracts";
import type { CapabilityDescriptor } from "../ipc/types";
import { whyNoRecords } from "../shell/capabilityCopy";
import type { EntitySelection } from "../state/studioStore";
import { Glide } from "../ui/Glide";
import { SlimAlert } from "../ui/SlimAlert";
import { RecordActionButton } from "./RecordActions";
import { recordAction } from "./reconcile";

const PAGE = 50;

export interface ExplorerView {
  readonly schemaId: string | null;
  readonly query: string;
}

export interface EntityExplorerProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly schemas: readonly EntitySchema[];
  readonly capabilities: readonly CapabilityDescriptor[];
  /** Held by the owner, so opening a record and coming back keeps the search. */
  readonly view: ExplorerView;
  readonly onViewChange: (view: ExplorerView) => void;
  readonly onSelect: (selection: EntitySelection) => void;
  /** Starts a new record of this kind. */
  readonly onCreate?: (schemaId: string) => void;
}

interface Listing {
  readonly schemaId: string;
  /** The search these rows answer; another one starts at the first page. */
  readonly search: string;
  readonly items: readonly EntitySummary[];
  readonly total: number;
  readonly next: number | null;
}

/** Browses one kind of record at a time, from the schemas the runtime reports. */
export function EntityExplorer(props: EntityExplorerProps) {
  const { client, projectId, headRev, schemas, view, onViewChange, onSelect } = props;
  const [loaded, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [page, setPage] = useState({ search: "", offset: 0 });
  const schema = schemas.find((s) => s.id === view.schemaId) ?? schemas[0];
  const schemaId = schema?.id;
  const { query } = view;
  const search = JSON.stringify([projectId, headRev, schemaId, query]);
  // Reset rather than ignored, or returning to a search would skip its first page.
  if (page.search !== search) setPage({ search, offset: 0 });
  const { offset } = page;
  // Another kind's rows would open the wrong record.
  const listing = loaded?.schemaId === schemaId ? loaded : null;

  useEffect(() => {
    if (!schemaId) return;
    let active = true;
    const request = { project_id: projectId, schema_id: schemaId, query, rev: headRev };
    client
      .invokeCommand("entity_search", { ...request, offset, limit: PAGE })
      .then((raw) => {
        if (!active) return;
        const parsed = parseEntitySearchResponse(raw);
        if (!parsed.ok) return setError(parsed.error);
        const { items, total, next_offset } = parsed.value;
        setError(null);
        setListing((prev) => ({
          schemaId,
          search,
          items:
            offset > 0 && prev?.search === search
              ? [...prev.items.slice(0, offset), ...items]
              : items,
          total,
          next: next_offset,
        }));
      })
      .catch((err) => active && setError(parseErrorPayload(err).message));
    return () => {
      active = false;
    };
  }, [client, headRev, offset, projectId, query, schemaId, search]);

  if (!schema) return <p className="wb-empty">{whyNoRecords(props.capabilities)}</p>;
  const creation = props.onCreate && recordAction(schema, props.capabilities, "create");
  const change = (next: Partial<ExplorerView>) => onViewChange({ ...view, ...next });

  return (
    <div className="ws-explorer">
      {schemas.length > 1 && (
        <Select
          label="Kind"
          options={schemas.map((s) => ({ value: s.id, label: s.label }))}
          value={schema.id}
          onValueChange={(next) => change({ schemaId: next })}
        />
      )}
      <Input
        label="Find"
        size="sm"
        type="search"
        placeholder={`Search ${schema.label}`}
        value={query}
        onChange={(e) => change({ query: e.target.value })}
      />
      {creation && (
        <div>
          <RecordActionButton
            label="Create record"
            action={creation}
            detail={`Create a new record in ${schema.label}`}
            onPress={() => props.onCreate?.(schema.id)}
          />
        </div>
      )}
      {error && (
        <SlimAlert tone="danger" title="These records can't be read.">
          {error}
        </SlimAlert>
      )}
      {listing?.items.length === 0 && <p className="wb-empty">Nothing matches.</p>}
      {listing && listing.items.length > 0 && (
        <div className="crt-glides">
          <ul className="ws-entity-list" aria-label={schema.label}>
            {listing.items.map(({ id, label }) => (
              <li key={id}>
                <button
                  type="button"
                  className="ws-entity-row crt-press"
                  onClick={() => onSelect({ schemaId: schema.id, entityId: id, label })}
                >
                  <span>{label}</span>
                  <span className="wb-palette-meta crt-voice-counts">{id}</span>
                </button>
              </li>
            ))}
          </ul>
          <Glide to=".ws-entity-row" follows />
        </div>
      )}
      {listing?.search === search && listing.next !== null && (
        <Button
          variant="secondary"
          size="sm"
          onClick={() => setPage({ search, offset: listing.next ?? 0 })}
        >
          Show more ({listing.items.length} of {listing.total})
        </Button>
      )}
    </div>
  );
}
