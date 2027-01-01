import { Input } from "@kb.ui/react";
import { useContext, useEffect, useState } from "react";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySummary } from "../ipc/types";
import { SearchableList } from "../outcome/SearchableList";
import { shownValue } from "../outcome/model";
import { RefSourceContext, type RefSourceValue, searchRecords } from "./RefSource";
import type { FieldRendererProps } from "./fieldRenderers";

const PAGE = 50;
const TYPING_MS = 200;
const NO_ITEMS: readonly EntitySummary[] = [];

interface Answer {
  /** Its rows can only be picked at this version, for this kind. */
  readonly scope: string;
  readonly query: string;
  readonly items: readonly EntitySummary[];
  readonly total: number;
  readonly error: string | null;
}

/** The records of one kind that match, asked for once typing pauses. A null query asks nothing. */
function useRecordSearch(source: RefSourceValue, schemaId: string, query: string | null) {
  const { client, projectId, rev } = source;
  const scope = JSON.stringify([projectId, rev, schemaId]);
  const [held, setHeld] = useState<Answer | null>(null);
  useEffect(() => {
    if (query === null) return;
    let active = true;
    const tell = (answer: Pick<Answer, "items" | "total" | "error">) =>
      active && setHeld({ scope, query, ...answer });
    const timer = setTimeout(
      () =>
        searchRecords({ client, projectId, rev }, schemaId, query, PAGE).then(
          ({ items, total }) => tell({ items, total, error: null }),
          (e) => tell({ items: NO_ITEMS, total: 0, error: parseErrorPayload(e).message }),
        ),
      query === "" ? 0 : TYPING_MS,
    );
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [client, projectId, rev, schemaId, scope, query]);
  const answer = held?.scope === scope ? held : null;
  return { answer, pending: query !== null && answer?.query !== query };
}

function Picker(p: FieldRendererProps & { readonly source: RefSourceValue }) {
  const { field, value, names, error, readOnly, onChange, source } = p;
  const schemaId = field.field_type.kind === "entity_ref" ? field.field_type.target_schema : "";
  const id = value.kind === "entity_ref" ? value.value : "";
  const [query, setQuery] = useState<string | null>(null);
  const { answer, pending } = useRecordSearch(source, schemaId, query);
  const { items = NO_ITEMS, total = 0 } = answer ?? {};
  const isListed = id === "" || items.some((item) => item.id === id);
  const name = source.nameOf(schemaId, id) ?? shownValue(value, names);
  const listed = isListed ? items : [{ id, label: name }, ...items];
  const typed = query?.toLowerCase() ?? "";
  /** An id only tells records apart that share a name, or shows why one was found by it. */
  const needsId = ({ id: other, label }: EntitySummary) =>
    other !== id &&
    (!label.toLowerCase().includes(typed) ||
      listed.some((item) => item.id !== other && item.label === label));
  return (
    <SearchableList
      label={field.label}
      error={error ?? (answer?.error ? `These records can't be read. ${answer.error}` : undefined)}
      readOnly={readOnly || field.constraints.readonly}
      placeholder="Find by name"
      emptyMessage={pending ? "Searching…" : "Nothing matches"}
      description={
        items.length < total
          ? `Showing ${items.length} of ${total}. Type more to narrow it.`
          : undefined
      }
      options={listed.map((item) => ({
        value: item.id,
        label: item.label,
        detail: item.id !== item.label && needsId(item) ? item.id : null,
      }))}
      value={id}
      isSearching={pending}
      onSearch={(text) => setQuery(text.trim())}
      onPick={(next) => {
        const picked = items.find((item) => item.id === next);
        if (picked) source.learn(schemaId, next, picked.label);
        onChange({ kind: "entity_ref", value: next });
      }}
    />
  );
}

/** Picks a linked record by name. Where nothing can look one up, it can only be read. */
export function EntityRefPicker(p: FieldRendererProps) {
  const source = useContext(RefSourceContext);
  if (source) return <Picker {...p} source={source} />;
  return <Input label={p.field.label} size="sm" value={shownValue(p.value, p.names)} readOnly />;
}
