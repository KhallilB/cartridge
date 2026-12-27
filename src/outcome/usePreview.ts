import { useEffect, useRef, useState } from "react";
import type { RecordEdit } from "../approvals/model";
import { fieldValuesEqual } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { EntitySchema, ErrorPayload } from "../ipc/types";
import { type PreviewRecord, parseChangePreview } from "./model";

export type { PreviewRecord } from "./model";

type Edits = readonly RecordEdit[];

export type PreviewState =
  | { readonly status: "loading" }
  | {
      readonly status: "failed";
      readonly message: string;
      /** True when the runtime won't take these edits, so saving them would fail too. */
      readonly refused: boolean;
      readonly last: readonly PreviewRecord[] | null;
      /** True while newer edits are being worked out. */
      readonly updating: boolean;
    }
  | {
      readonly status: "ready";
      /** A refused record keeps its last good `after` and `notes`, with the reason in `error`. */
      readonly records: readonly PreviewRecord[];
      /** True while `records` still answers an earlier set of edits. */
      readonly updating: boolean;
    };

const NO_SCHEMAS: readonly EntitySchema[] = [];
const LOADING: PreviewState = { status: "loading" };
const NOTHING_CHANGED: PreviewState = { status: "ready", records: [], updating: false };

/** What there is to show, however the last question went. */
export function latestRecords(state: PreviewState): readonly PreviewRecord[] {
  if (state.status === "loading") return [];
  return (state.status === "ready" ? state.records : state.last) ?? [];
}

type RecordIds = Pick<PreviewRecord, "schema_id" | "entity_id">;

const findRecord = <T extends RecordIds>(records: readonly T[], edit: RecordEdit) =>
  records.find((r) => r.schema_id === edit.schemaId && r.entity_id === edit.entityId);

/** A refused record goes on showing what the last accepted edits did. */
export const keepLastGood = (records: readonly PreviewRecord[], last: readonly PreviewRecord[]) =>
  records.map((record) => {
    const { schema_id: schemaId, entity_id: entityId, after } = record;
    const good = findRecord(last, { schemaId, entityId, fields: {} });
    return after || !good ? record : { ...record, after: good.after, notes: good.notes };
  });

const keepFields = (edit: RecordEdit, keep: (field: string) => boolean): RecordEdit => ({
  ...edit,
  fields: Object.fromEntries(Object.entries(edit.fields).filter(([name]) => keep(name))),
});

const countFields = (edit: RecordEdit | undefined) => Object.keys(edit?.fields ?? {}).length;

async function askPreview(
  client: StudioClient,
  projectId: string,
  rev: number,
  edits: Edits,
): Promise<readonly PreviewRecord[]> {
  const raw = await client.invokeCommand("change_preview", {
    project_id: projectId,
    rev,
    edits: edits.map((e) => ({ schema_id: e.schemaId, entity_id: e.entityId, fields: e.fields })),
  });
  const parsed = parseChangePreview(raw);
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
  const { project_id, rev: readRev, records } = parsed.value;
  const answers = edits.map((edit) => {
    const record = findRecord(records, edit);
    return record && { ...record, edits: edit.fields };
  });
  if (
    project_id !== projectId ||
    readRev !== rev ||
    !answers.every((answer) => answer !== undefined)
  )
    throw { code: "INVALID_RESPONSE", message: "The answer was for a different record" };
  return answers;
}

/** How many answers about unchanged records are kept, the newest. */
const KEPT = 20;
/** How long one can take before it may be asked again. Until then its answer is waited for. */
const RETRY_MS = 30_000;
const unchanged = new WeakMap<StudioClient, Map<string, Promise<readonly PreviewRecord[]>>>();

/** Asks once what unchanged records are like in a version, as the editor and the chat both do. */
const askOnce: typeof askPreview = (client, projectId, rev, edits) => {
  if (edits.some((edit) => countFields(edit) > 0)) return askPreview(client, projectId, rev, edits);
  const answers = unchanged.get(client) ?? new Map<string, Promise<readonly PreviewRecord[]>>();
  unchanged.set(client, answers);
  const question = JSON.stringify([projectId, rev, edits]);
  const known = answers.get(question);
  if (known) return known;
  const answer = askPreview(client, projectId, rev, edits);
  answers.set(question, answer);
  for (const old of [...answers.keys()].slice(0, -KEPT)) answers.delete(old);
  // One that failed or never comes can be asked again.
  const forget = () => answers.get(question) === answer && answers.delete(question);
  const late = setTimeout(forget, RETRY_MS);
  answer.catch(forget).finally(() => clearTimeout(late));
  return answer;
};

/** By kind of record, the fields that belong to one member and can be removed with it. */
type MemberFields = Readonly<Record<string, readonly string[]>>;

export const memberFields = (schemas: readonly EntitySchema[]): MemberFields =>
  Object.fromEntries(
    schemas.map(({ id, fields }) => [
      id,
      fields.filter((f) => typeof f.display?.member === "number").map(({ name }) => name),
    ]),
  );

const isNoChange = ({ fields }: RecordEdit, { before }: PreviewRecord) =>
  Object.entries(fields).every(([name, value]) =>
    fieldValuesEqual(before.record.fields[name], value),
  );

/**
 * Before and after for these edits. The runtime refuses a record whose edits change nothing, and an
 * edit to a member that another edit removes, so those are left out.
 */
export async function previewEdits(
  client: StudioClient,
  projectId: string,
  rev: number,
  edits: Edits,
  members: MemberFields = {},
): Promise<readonly PreviewRecord[]> {
  const ask = (asked: Edits) => askOnce(client, projectId, rev, asked);
  const records = await ask(edits);
  const real = edits.map((edit) => {
    const record = findRecord(records, edit);
    return record?.error && isNoChange(edit, record) ? { ...edit, fields: {} } : edit;
  });
  // A preview without member edits shows which members remain.
  const shared = real.map((edit) => {
    const rest = keepFields(edit, (name) => !members[edit.schemaId]?.includes(name));
    return findRecord(records, edit)?.error && countFields(rest) > 0 ? rest : edit;
  });
  if (shared.every((edit, i) => countFields(edit) === countFields(edits[i]))) return records;

  const remaining = await ask(shared);
  const kept = real.map((edit, i) => {
    const left = findRecord(remaining, edit)?.after?.record.fields;
    return left ? keepFields(edit, (name) => Object.hasOwn(left, name)) : (shared[i] ?? edit);
  });
  const sameAs = (other: Edits) =>
    kept.every((edit, i) => countFields(edit) === countFields(other[i]));
  if (sameAs(edits)) return records;
  return sameAs(shared) ? remaining : ask(kept);
}

/** How a preview is asked for. `isWanted` tells later whether anyone still waits for it. */
export type AskPreview = (
  client: StudioClient,
  projectId: string,
  rev: number,
  edits: Edits,
  members: MemberFields,
  isWanted: () => boolean,
) => Promise<readonly PreviewRecord[]>;

interface Answer {
  readonly subject: string;
  readonly question: string;
  readonly attempt: number;
  /** What the project's kinds of record were when this was asked. */
  readonly askedWith: readonly EntitySchema[];
  readonly records: readonly PreviewRecord[] | null;
  readonly failure: ErrorPayload | null;
}

/** Works out what these edits do, once they stop changing for `delayMs`. */
export function usePreview(
  client: StudioClient | undefined,
  projectId: string,
  rev: number,
  edits: Edits,
  delayMs = 80,
  /** Tell a member's fields apart, so edits to removed members can be left out. */
  schemas = NO_SCHEMAS,
  ask: AskPreview = previewEdits,
): PreviewState {
  const subject = JSON.stringify([projectId, rev, edits.map((e) => [e.schemaId, e.entityId])]);
  const question = JSON.stringify([projectId, rev, edits]);
  const [held, setHeld] = useState<Answer | null>(null);
  if (held && held.subject !== subject) setHeld(null);
  const [attempt, setAttempt] = useState(0);
  const isAnswer = held?.question === question && held.attempt === attempt;
  // Each project refresh brings a new array, and a preview that failed before it may work now.
  if (isAnswer && held.failure && held.askedWith !== schemas) setAttempt(attempt + 1);
  const latest = useRef({ schemas, ask });
  useEffect(() => {
    latest.current = { schemas, ask };
  }, [schemas, ask]);
  const asking = client !== undefined && edits.length > 0;
  // As text, because each project refresh brings the same kinds of record in a new array.
  const members = JSON.stringify(memberFields(schemas));

  useEffect(() => {
    if (!client || !asking) return;
    // Read back from the text, so an equal set of edits in a new array isn't asked about again.
    const [project, version, asked] = JSON.parse(question) as [string, number, Edits];
    let active = true;
    const timer = setTimeout(() => {
      const { schemas: askedWith, ask } = latest.current;
      const settle = (
        answer: (last: readonly PreviewRecord[] | null) => Pick<Answer, "records" | "failure">,
      ) => {
        if (!active) return;
        setHeld((prev) => {
          const last = prev?.subject === subject ? prev.records : null;
          return { subject, question, attempt, askedWith, ...answer(last) };
        });
      };
      const known = JSON.parse(members) as MemberFields;
      ask(client, project, version, asked, known, () => active).then(
        (records) =>
          settle((last) => ({ failure: null, records: keepLastGood(records, last ?? []) })),
        (e) => settle((last) => ({ failure: parseErrorPayload(e), records: last })),
      );
    }, delayMs);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [client, asking, subject, question, attempt, delayMs, members]);

  if (edits.length === 0) return NOTHING_CHANGED;
  if (!held || held.subject !== subject) return LOADING;
  const { records, failure } = held;
  const updating = !isAnswer;
  if (failure !== null) {
    const refused = failure.code === "INVALID_PARAMS";
    return { status: "failed", message: failure.message, refused, last: records, updating };
  }
  return records ? { status: "ready", records, updating } : LOADING;
}
