import { newRequestId } from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import { parseAuthoringReconcileResponse, parseErrorPayload } from "../ipc/contracts";
import type {
  AuthoringDiagnostic,
  AuthoringReconcileResponse,
  CapabilityDescriptor,
  EntityResource,
  EntitySchema,
  FieldValue,
  ProposalSummary,
  ReconcileMode,
} from "../ipc/types";
import { shownValue } from "../outcome/model";
import { type RefSourceValue, linkText } from "./RefSource";

export interface RecordAction {
  /** Why it can't be used now, or null when it can. */
  readonly reason: string | null;
}

/** Whether this kind of record offers an action. Null when it never does. */
export function recordAction(
  schema: EntitySchema,
  capabilities: readonly CapabilityDescriptor[],
  op: "create" | "delete",
): RecordAction | null {
  if (!schema.operations?.includes(op)) return null;
  const cap = capabilities.find(({ kind }) => kind === `entity_${op}`);
  if (cap?.available) return { reason: null };
  return { reason: cap?.reason ?? `Cartridge can't ${op} this game's records yet` };
}

export type SuggestResult =
  | {
      readonly kind: "suggested";
      readonly proposal: ProposalSummary;
      readonly warnings: readonly AuthoringDiagnostic[];
    }
  | { readonly kind: "refused"; readonly diagnostics: readonly AuthoringDiagnostic[] }
  | { readonly kind: "conflict" }
  /** `spent` when the request id was already used for one that is decided. */
  | { readonly kind: "failed"; readonly message: string; readonly spent?: boolean };

export interface SuggestTarget {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly rev: number;
}

async function reconcile(
  { client, projectId, rev }: SuggestTarget,
  mode: ReconcileMode,
  resource: EntityResource,
  requestId?: string,
): Promise<AuthoringReconcileResponse> {
  const parsed = parseAuthoringReconcileResponse(
    await client.invokeCommand("authoring_reconcile", {
      project_id: projectId,
      expected_revision: rev,
      mode,
      resources: [resource],
      ...(requestId !== undefined ? { request_id: requestId } : {}),
    }),
  );
  if (!parsed.ok) throw { code: "INVALID_RESPONSE", message: parsed.error };
  const answer = parsed.value;
  if (answer.project_id !== projectId || answer.rev !== rev || answer.mode !== mode)
    throw { code: "INVALID_RESPONSE", message: "The answer was for something else" };
  return answer;
}

/** Checks a change to one record, then suggests it. `isWanted` is asked before anything is stored. */
export async function suggestRecord(
  target: SuggestTarget,
  resource: EntityResource,
  requestId: string,
  isWanted: () => boolean,
): Promise<SuggestResult> {
  try {
    const checked = await reconcile(target, "dry_run", resource);
    if (!checked.ok)
      return checked.diagnostics.length > 0
        ? { kind: "refused", diagnostics: checked.diagnostics }
        : { kind: "failed", message: "It can't be done, and no reason was given." };
    if (!isWanted()) return { kind: "failed", message: "It isn't wanted any more" };
    const { proposal, diagnostics } = await reconcile(target, "propose", resource, requestId);
    if (proposal?.status !== "pending" || proposal.expected_revision !== target.rev)
      return { kind: "failed", message: "Try again.", spent: true };
    return { kind: "suggested", proposal, warnings: diagnostics };
  } catch (error) {
    const { code, message, diagnostics } = parseErrorPayload(error);
    if (code === "REVISION_CONFLICT") return { kind: "conflict" };
    return diagnostics?.length ? { kind: "refused", diagnostics } : { kind: "failed", message };
  }
}

/** Keeps one request id for one attempt, so a retry can't store the same suggestion twice. */
export function createAttempts() {
  let held: { readonly key: string; readonly id: string } | null = null;
  return {
    idFor(target: SuggestTarget, resource: EntityResource): string {
      const key = JSON.stringify([target.projectId, target.rev, resource]);
      if (held?.key !== key) held = { key, id: newRequestId("edit") };
      return held.id;
    },
    done: () => {
      held = null;
    },
  };
}

const FIELD_PATH = /^(?:\/resources\/0)?\/fields\/([^/]+)(?:\/|$)/;

/** What went wrong, with how to mend it. */
export function diagnosticText({ message, suggested_fix }: AuthoringDiagnostic): string {
  const said = message.trim().replace(/([^.!?])$/, "$1.");
  return [said, suggested_fix?.trim()].filter(Boolean).join(" ");
}

export interface PlacedDiagnostics {
  readonly fields: Readonly<Record<string, string>>;
  /** Those about no field on screen, in the order they came. */
  readonly rest: readonly string[];
}

/** Puts each problem on the field it is about, if that is on screen. None is dropped. */
export function placeDiagnostics(
  diagnostics: readonly AuthoringDiagnostic[],
  onScreen: ReadonlySet<string>,
): PlacedDiagnostics {
  const fields: Record<string, string> = {};
  const rest: string[] = [];
  for (const diagnostic of diagnostics) {
    const [, name] = FIELD_PATH.exec(diagnostic.field_path ?? "") ?? [];
    const text = diagnosticText(diagnostic);
    if (name === undefined || !onScreen.has(name)) rest.push(text);
    else fields[name] = Object.hasOwn(fields, name) ? `${fields[name]} ${text}` : text;
  }
  return { fields, rest };
}

/** Longer than this, a suggestion's own words are cut. */
const MAX_WORDS = 200;

const clip = (words: string) => {
  const line = words.replace(/\s+/g, " ").trim();
  return line.length > MAX_WORDS ? `${line.slice(0, MAX_WORDS - 1).trimEnd()}…` : line;
};

/** Each value by its label, as a person reads it. The runtime repeats these words on the suggestion. */
function listValues(
  { fields }: EntitySchema,
  values: Readonly<Record<string, FieldValue>>,
  links: RefSourceValue | null,
  between: string,
): string {
  return fields
    .filter(({ name, display }) => Object.hasOwn(values, name) && !display?.technical)
    .map((field) => {
      const value = values[field.name];
      return `${field.label}${between}${linkText(links, field, value) ?? shownValue(value, undefined, field)}`;
    })
    .join(", ");
}

/** "New record in Lamps: Pier, Room Cellar" */
export function createWords(
  schema: EntitySchema,
  values: Readonly<Record<string, FieldValue>>,
  links: RefSourceValue | null,
): string {
  const named = schema.fields.find(({ field_type: type }) => type.kind === "text");
  const text = named && values[named.name];
  const name = text?.kind === "text" ? text.value.trim() : "";
  const linked = Object.fromEntries(
    Object.entries(values).filter(([, value]) => value.kind === "entity_ref"),
  );
  const said = [name, listValues(schema, linked, links, " ")].filter(Boolean).join(", ");
  return clip(`New record in ${schema.label}${said ? `: ${said}` : ""}`);
}

export const updateWords = (
  schema: EntitySchema,
  title: string,
  values: Readonly<Record<string, FieldValue>>,
  links: RefSourceValue | null,
): string => {
  const said = listValues(schema, values, links, " to ");
  return clip(`Change ${title}${said ? `: ${said}` : ""}`);
};

export const deleteWords = (schema: EntitySchema, title: string): string =>
  clip(`Delete ${title} from ${schema.label}`);
