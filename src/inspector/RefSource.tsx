import {
  type ReactNode,
  createContext,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { StudioClient } from "../ipc/client";
import { type EntitySearchResponse, parseEntitySearchResponse } from "../ipc/contracts";
import type { FieldDescriptor, FieldValue, RecordRef } from "../ipc/types";

/** The most rows one search may ask for. A record past them goes by its id. */
const ROWS = 100;

export interface RefSourceValue {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly rev: number;
  /** What the record list calls it, or undefined until that is known. */
  readonly nameOf: (schemaId: string, id: string) => string | undefined;
  /** Remembers the name of a record that was just picked. */
  readonly learn: (schemaId: string, id: string, name: string) => void;
}

/** Where linked records are looked up. Without one, a link can only be read. */
export const RefSourceContext = createContext<RefSourceValue | null>(null);

/** Refuses an answer about another project, version or kind, whose ids mean something else. */
export async function searchRecords(
  { client, projectId, rev }: Pick<RefSourceValue, "client" | "projectId" | "rev">,
  schemaId: string,
  query: string,
  limit: number,
): Promise<EntitySearchResponse> {
  const params = { project_id: projectId, schema_id: schemaId, query, rev, offset: 0, limit };
  const parsed = parseEntitySearchResponse(await client.invokeCommand("entity_search", params));
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
  const { project_id, rev: readRev, schema_id } = parsed.value;
  if (project_id !== projectId || readRev !== rev || schema_id !== schemaId)
    throw { code: "INVALID_RESPONSE", message: "The answer was for another version." };
  return parsed.value;
}

const linkedIds = (value: FieldValue | undefined): readonly string[] => {
  if (value?.kind === "list") return value.value.flatMap(linkedIds);
  return value?.kind === "entity_ref" && value.value.trim() ? [value.value] : [];
};

/** True for a link, and for a list of them. */
export const isLinkField = ({ field_type: type }: FieldDescriptor): boolean =>
  type.kind === "entity_ref" || (type.kind === "list" && type.item_type.kind === "entity_ref");

/** What a link's records are called, or undefined while that isn't known of each. */
export function linkText(
  source: RefSourceValue | null,
  { field_type: type }: Pick<FieldDescriptor, "field_type">,
  value: FieldValue | undefined,
): string | undefined {
  const link = type.kind === "list" ? type.item_type : type;
  if (!source || !value || link.kind !== "entity_ref") return undefined;
  if (value.kind === "entity_ref")
    return value.value.trim() ? source.nameOf(link.target_schema, value.value) : "nothing";
  if (value.kind !== "list") return undefined;
  const items = value.value.map((item) => linkText(source, { field_type: link }, item));
  if (items.includes(undefined)) return undefined;
  return items.join(", ") || "None";
}

/** Every record these values link to. */
export function refsIn(
  fields: readonly FieldDescriptor[],
  ...all: readonly Readonly<Record<string, FieldValue>>[]
): readonly RecordRef[] {
  return fields.flatMap(({ name, field_type: type }) => {
    const link = type.kind === "list" ? type.item_type : type;
    if (link.kind !== "entity_ref") return [];
    const ids = all.flatMap((values) => linkedIds(values[name]));
    return ids.map((id) => ({ schema_id: link.target_schema, id }));
  });
}

const keyOf = (schemaId: string, id: string) => JSON.stringify([schemaId, id]);
const NO_NAMES: ReadonlyMap<string, string> = new Map();

export interface RefNamesProps {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  readonly rev: number;
  readonly refs: readonly RecordRef[];
}

/** The searches begun for one client, project and version. A late answer to another is dropped. */
interface Lookup {
  readonly from: Pick<RefSourceValue, "client" | "projectId" | "rev">;
  readonly asked: Set<string>;
}

/** Names for linked records, read at this version only: an id can mean another record later. */
export function useRefSource({ client, projectId, rev, refs }: RefNamesProps) {
  const scope = useMemo(() => ({ client, projectId, rev }), [client, projectId, rev]);
  const [held, setHeld] = useState({ scope, names: NO_NAMES });
  const names = held.scope === scope ? held.names : NO_NAMES;
  const learn = useCallback(
    (schemaId: string, id: string, name: string) =>
      setHeld((prev) => {
        const known = prev.scope === scope ? prev.names : NO_NAMES;
        return { scope, names: new Map([...known, [keyOf(schemaId, id), name]]) };
      }),
    [scope],
  );
  const missing = refs.map((ref) => keyOf(ref.schema_id, ref.id)).filter((key) => !names.has(key));
  const wanted = JSON.stringify([...new Set(missing)]);
  const lookup = useRef<Lookup | null>(null);
  // Runs before the effect below, which then searches with the new lookup.
  useEffect(() => {
    lookup.current = client ? { from: { client, projectId, rev }, asked: new Set() } : null;
    return () => {
      lookup.current = null;
    };
  }, [client, projectId, rev]);
  useEffect(() => {
    const mine = lookup.current;
    if (!mine) return;
    for (const key of JSON.parse(wanted) as readonly string[]) {
      if (mine.asked.has(key)) continue;
      mine.asked.add(key);
      const [schemaId = "", id = ""] = JSON.parse(key) as readonly string[];
      searchRecords(mine.from, schemaId, id, ROWS).then(
        ({ items }) => {
          const found = items.find((item) => item.id === id);
          if (lookup.current === mine && found) learn(schemaId, id, found.label);
        },
        // It then has no known name.
        () => {},
      );
    }
  }, [wanted, learn]);
  return useMemo<RefSourceValue | null>(
    () =>
      client
        ? {
            ...{ client, projectId, rev, learn },
            nameOf: (schemaId, id) => names.get(keyOf(schemaId, id)),
          }
        : null,
    [client, projectId, rev, learn, names],
  );
}

export function RefSource({
  children,
  ...source
}: RefNamesProps & { readonly children: ReactNode }) {
  return <RefSourceContext value={useRefSource(source)}>{children}</RefSourceContext>;
}
