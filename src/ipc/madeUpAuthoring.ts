import type { MadeUpRecord } from "./madeUpPatrols";
import type {
  AuthoringDiagnostic,
  AuthoringReconcileResponse,
  EntityResource,
  EntitySchema,
  FieldDescriptor,
  FieldValue,
} from "./types";

type Records = Readonly<Record<string, MadeUpRecord["fields"]>>;

const kindOf = (id: string) => id.slice(0, id.lastIndexOf(":"));

/** The record list of a made-up game whose ids name their kind, as in `places:4`. */
export const listMadeUp = (records: Records, schemaId: string) =>
  Object.entries(records)
    .filter(([id]) => kindOf(id) === schemaId)
    .map(([id, { name }]) => ({
      id,
      label: String((name as FieldValue | undefined)?.value ?? "") || id,
    }));

const problem = (
  resource: EntityResource,
  code: string,
  name: string | null,
  message: string,
  fix: string,
  constraints: Readonly<Record<string, string>> = {},
): AuthoringDiagnostic => ({
  code,
  severity: "error",
  resource_ref: resource.ref,
  field_path: name === null ? null : `/fields/${name}`,
  message,
  constraints,
  suggested_fix: fix,
});

const linksOf = (value: FieldValue | undefined): readonly string[] => {
  if (value?.kind === "list") return value.value.flatMap(linksOf);
  return value?.kind === "entity_ref" ? [value.value] : [];
};

function checkField(
  resource: EntityResource,
  { name, label, field_type: type, constraints: { min, max } }: FieldDescriptor,
  value: FieldValue | undefined,
  records: Records,
): readonly AuthoringDiagnostic[] {
  const say = (code: string, message: string, fix: string, limits = {}) => [
    problem(resource, code, name, message, fix, limits),
  ];
  if (value === undefined)
    return type.kind === "entity_ref"
      ? say("MISSING_FIELD", `${label} is missing.`, "Choose a record from the list.")
      : [];
  if (linksOf(value).some((id) => !records[id]))
    return say("ENTITY_REF_MISSING", `${label} links to nothing.`, "Choose one from the list.");
  if (type.kind === "text" && String(value.value).trim() === "")
    return say("CONSTRAINT_VIOLATION", `${label} is empty.`, "Type a name.");
  if (typeof value.value === "number" && (value.value < (min ?? 0) || value.value > (max ?? 255)))
    return say(
      "FIELD_OUT_OF_RANGE",
      `${label} ${value.value} is out of range.`,
      `Use ${min} to ${max}.`,
      { min: String(min), max: String(max), actual: String(value.value) },
    );
  return [];
}

function check(
  resource: EntityResource,
  schema: EntitySchema | undefined,
  records: Records,
): readonly AuthoringDiagnostic[] {
  const { op, id = "", fields = {} } = resource;
  if (!schema)
    return [problem(resource, "UNKNOWN_SCHEMA", null, "There is no such kind.", "Choose another.")];
  if (op !== "create" && !records[id])
    return [problem(resource, "ENTITY_REF_MISSING", null, "It isn't there.", "Choose another.")];
  if (op === "delete") {
    const user = Object.entries(records).find(
      ([other, values]) =>
        other !== id && Object.values(values).some((v) => linksOf(v as FieldValue).includes(id)),
    );
    if (!user) return [];
    const name = (user[1].name as FieldValue).value;
    const message = `${name} still links to it.`;
    return [problem(resource, "ENTITY_IN_USE", null, message, `Change ${name} first.`)];
  }
  return schema.fields
    .filter(({ name }) => op === "create" || Object.hasOwn(fields, name))
    .flatMap((field) => checkField(resource, field, fields[field.name], records));
}

/** What `authoring_reconcile` answers for one record, and the records once it is saved. */
export function reconcileMadeUp(
  resource: EntityResource,
  schemas: readonly EntitySchema[],
  records: Records,
): {
  readonly answer: Omit<AuthoringReconcileResponse, "project_id" | "rev" | "mode">;
  readonly after: Records;
} {
  const { ref, op, schema_id, fields = {} } = resource;
  const diagnostics = check(
    resource,
    schemas.find(({ id }) => id === schema_id),
    records,
  );
  const ok = diagnostics.length === 0;
  const last = Math.max(
    0,
    ...listMadeUp(records, schema_id).map(({ id }) => Number(id.split(":")[1])),
  );
  const id = resource.id ?? `${schema_id}:${last + 1}`;
  const { [id]: before, ...others } = records;
  const cost = { patch_count: ok ? 1 : 0, bytes_changed: ok ? 1 : 0 };
  const planned = {
    resource_ref: ref,
    kind: "entity",
    schema_id,
    resolved_op: op,
    resolved_id: id,
  };
  return {
    answer: {
      ok,
      resolved_order: [ref],
      resolved_refs: ok ? { [ref]: id } : {},
      planned_operations: ok ? [{ ...planned, ...cost }] : [],
      ...cost,
      diagnostics,
    },
    after: op === "delete" ? others : { ...records, [id]: { ...before, ...fields } },
  };
}
