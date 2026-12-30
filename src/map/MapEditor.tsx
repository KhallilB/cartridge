import { Button, ToggleButton, ToggleGroup } from "@kb.ui/react";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { recordKey } from "../approvals/adjustments";
import { type RecordEdit, count } from "../approvals/model";
import { commitEdit, revisionOf, stageEdits, whyNotSaved } from "../approvals/versionActions";
import { SaveFooter } from "../inspector/SaveFooter";
import type { InspectorNotice } from "../inspector/SchemaInspector";
import {
  cleanMemberEditsOnOrderChange,
  dependentFieldsToClear,
  isReplacementMemberField,
  resolveEditCapability,
  validateDraft,
} from "../inspector/model";
import type { MapGuard } from "../inspector/useUnsavedEdits";
import type { StudioClient } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { CapabilityDescriptor, EntitySchema, FieldAvailability } from "../ipc/types";
import { RecordChange } from "../outcome/RecordChange";
import { type PreviewRecord, type RecordRef, isStillThere } from "../outcome/model";
import { type Names, useNames } from "../outcome/useNames";
import { latestRecords, usePreview } from "../outcome/usePreview";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { SharedPeople } from "./SharedPeople";
import { fieldsFor, labelsOf } from "./draftEdits";
import { type MapLook, refKey } from "./look";
import { type MapStore, type SetAside, useMapState } from "./mapStore";
import { type Place, placeFields, readPlace, takenBack } from "./place";
import { useMapLights } from "./useMapLights";

type Edits = readonly RecordEdit[];

export interface MapEditorProps {
  readonly client: StudioClient;
  readonly projectId: string;
  /** The version the map shows, which can be behind `headRev` for a moment. */
  readonly rev: number;
  readonly headRev: number;
  /** The map they are on. */
  readonly look: MapLook;
  readonly name: string;
  readonly person: RecordRef;
  /** The record behind this one, if there is one. */
  readonly linked: RecordRef | undefined;
  readonly schemas: readonly EntitySchema[];
  readonly capabilities: readonly CapabilityDescriptor[];
  readonly draft: Edits;
  readonly discards: number;
  /** Whether the map has two ways to show them, before and after the changes. */
  readonly canCompare: boolean;
  /** The version they were last saved as, if nobody else was saved here since. */
  readonly savedAs: number | undefined;
  readonly store: MapStore;
  readonly edits: MapGuard;
  /** Where Discard and Save go, below what scrolls. */
  readonly foot: HTMLElement | null;
  readonly onOpenRecord: (record: RecordRef) => void;
  readonly onPickOther: (mapId: string, person: RecordRef) => void;
  /** Only while a game runs an older version. */
  readonly onLoadLatest: (() => Promise<void> | void) | undefined;
  readonly onCommitted: (rev: number) => void | Promise<void>;
  readonly onNotify: (notice: InspectorNotice) => void;
}

type SaveState =
  | { readonly kind: "idle" | "saving" }
  /** Until After has caught up with the edits, at the version Save was pressed in. */
  | { readonly kind: "waiting"; readonly rev: number }
  | { readonly kind: "error"; readonly message: string };

/** A complete answer, which stays on screen until the next one is. */
interface Read {
  readonly rev: number;
  readonly answers: readonly PreviewRecord[];
  readonly names: Names;
  readonly asked: Edits;
}

interface Saved {
  readonly rev: number;
  readonly as: number;
  readonly edits: Edits;
}
type Errors = Readonly<Record<string, string>>;

const NO_EDITS: Edits = [];
const NONE_UNDONE = { sight: false, look: false };
const MOVED_ON = { code: "REVISION_CONFLICT", message: "" };
const NO_NAMES: Names = new Map();
const NO_AVAILABILITY: Readonly<Record<string, FieldAvailability>> = {};
const editTo = (ref: RecordRef, fields: RecordEdit["fields"]): RecordEdit => ({
  schemaId: ref.schema_id,
  entityId: ref.id,
  fields,
});
const refOf = ({ schema_id, entity_id: id }: PreviewRecord): RecordRef => ({ schema_id, id });
const isAny = ({ fields }: RecordEdit) => Object.keys(fields).length > 0;
export const countFields = (edits: Edits) =>
  edits.reduce((sum, { fields }) => sum + Object.keys(fields).length, 0);

/** What the first record says about the second, when the second can't be shown. */
const linkProblem = ({ before, after }: PreviewRecord) =>
  (after?.outcome ?? before.outcome)?.link_problem;

/** The same without that, as it is said where the second record would be. */
function withoutProblem(answer: PreviewRecord): PreviewRecord {
  const strip = <T extends PreviewRecord["after"]>(view: T): T =>
    view?.outcome
      ? { ...view, outcome: { ...view.outcome, link_problem: undefined } as typeof view.outcome }
      : view;
  return { ...answer, before: strip(answer.before), after: strip(answer.after) };
}

const SIDES = [
  ["now", "Now"],
  ["after", "After"],
] as const;

/** Which of the two the map shows. */
function ShownSide({ store, onGone }: { readonly store: MapStore; readonly onGone: () => void }) {
  // Whoever is dragged goes where the changes will put them.
  const showing = useMapState(store, (state) => (state.drag ? "after" : state.showing));
  const group = useRef<HTMLDivElement>(null);
  const gone = useRef(onGone);
  useLayoutEffect(() => {
    gone.current = onGone;
  });
  // It goes with the last change, and focus must not fall to the page.
  useLayoutEffect(() => {
    const on = group.current;
    return () => {
      if (on?.contains(document.activeElement)) gone.current();
    };
  }, []);
  return (
    <ToggleGroup
      ref={group}
      aria-label="Shown on the map"
      value={[showing]}
      onValueChange={(next) => {
        const side = SIDES.find(([side]) => side !== showing && next.includes(side));
        if (side) store.dispatch({ type: "show", showing: side[0] });
      }}
    >
      {SIDES.map(([side, label]) => (
        <ToggleButton key={side} value={side} size="sm">
          {label}
        </ToggleButton>
      ))}
    </ToggleGroup>
  );
}

/** For changes that are held, but whose record isn't on screen. */
export const HeldNotice = ({ changes }: { readonly changes: number }) => (
  <SlimAlert tone="warning" title="Can't be saved here.">
    {count(changes, "change")} {changes === 1 ? "is" : "are"} to something the map no longer shows.
  </SlimAlert>
);

interface SetAsideNoticeProps {
  readonly setAside: readonly SetAside[];
  readonly schemas: readonly EntitySchema[];
  readonly onSeen: () => void;
}

/** For changes that a new version left without a record they are sure to be for. */
export function SetAsideNotice({ setAside, schemas, onSeen }: SetAsideNoticeProps) {
  const inWords = ({ name, edits }: SetAside) => {
    const labels = new Intl.ListFormat("en-GB").format(labelsOf(edits, schemas));
    return edits.length > 0
      ? `Your ${count(countFields(edits), "change")} to ${name} (${labels})`
      : `What you were typing for ${name}`;
  };
  return (
    <SlimAlert
      tone="warning"
      title="Not carried over."
      actions={
        <Button type="button" variant="secondary" size="sm" onClick={onSeen}>
          Got it
        </Button>
      }
    >
      {setAside.map(inWords).join(". ")}. The new version can have someone or something else in that
      place, so nothing was put there.
    </SlimAlert>
  );
}

/** Whoever is picked and the record behind them, before and after, saved together. */
export function MapEditor(p: MapEditorProps) {
  const { client, projectId, rev, headRev, schemas, draft, store, onCommitted } = p;
  const [saveState, setSaveState] = useState<SaveState>({ kind: "idle" });
  /** Saved from `rev`, but not on screen until the version that has it is. */
  const [saved, setSaved] = useState<Saved | null>(null);
  /** Why typed text can't be read, by record and then by field. */
  const [rawErrors, setRawErrors] = useState<Readonly<Record<string, Errors>>>({});
  const [epoch, setEpoch] = useState(p.discards);
  if (epoch !== p.discards) setEpoch(p.discards);
  const statusRef = useRef<HTMLOutputElement>(null);
  const id = useId();

  const schemaOf = (ref: RecordRef) => schemas.find((schema) => schema.id === ref.schema_id);
  const refs = [p.person, ...(p.linked && schemaOf(p.linked) ? [p.linked] : [])];
  const kept = saved?.rev === rev ? saved.edits : NO_EDITS;
  const own = refs.map((ref) => editTo(ref, fieldsFor(draft, ref)));
  const asked = own.map(({ schemaId, entityId, fields }) => {
    const ref = { schema_id: schemaId, id: entityId };
    return editTo(ref, { ...fieldsFor(kept, ref), ...fields });
  });
  const preview = usePreview(client, projectId, rev, asked, undefined, schemas);
  const lists = refs.flatMap(
    (ref) => schemaOf(ref)?.fields.flatMap(({ display }) => display?.names ?? []) ?? [],
  );
  const names = useNames(client, projectId, rev, lists);
  const answers = latestRecords(preview);
  const isRead = answers.length > 0 && names !== null;
  const [last, setLast] = useState<Read | null>(null);
  const isNew =
    last?.answers !== answers ||
    last.names !== names ||
    JSON.stringify(last.asked) !== JSON.stringify(asked);
  if (isRead && isNew) setLast({ rev, answers, names, asked });
  const unreadable = preview.status === "failed" && answers.length === 0 ? preview.message : null;
  const now = isRead ? { rev, answers, names, asked } : unreadable === null ? last : null;

  // What the newer version already has is no longer a change, also once a later one lacks it.
  const isFresh = isRead && kept === NO_EDITS;
  useEffect(() => {
    if (isFresh) store.dispatch({ type: "rebase", now: answers, schemas: p.schemas });
  }, [isFresh, answers, store, p.schemas]);

  const isFailed = preview.status === "failed";
  const updating = !isRead || preview.status === "loading" || preview.updating;
  const refreshing = rev !== headRev || (now !== null && now.rev !== rev);
  const saving = saveState.kind === "waiting" || saveState.kind === "saving";
  const locked = saving || refreshing;
  const editCap = resolveEditCapability(p.capabilities);

  const { width, height } = p.look;
  const self = now?.answers[0];
  const kind = schemaOf(p.person);
  const readAt = now?.rev ?? rev;
  const { sight, look } = self ? takenBack(self, now?.asked[0]?.fields ?? {}) : NONE_UNDONE;
  const isLocked = locked || !editCap.editable;
  const place = useMemo((): Place | null | undefined => {
    if (!self || !kind) return unreadable === null ? undefined : null;
    const read = readPlace(self, kind, { width, height });
    if (!read) return null;
    // What was just saved is no change either, though the version on screen lacks it.
    const has = fieldsFor(kept, read.ref);
    const [x, y] = [read.x, read.y].map((of) => ({ ...of, base: has[of.field] ?? of.base }));
    const undone = { sight, look };
    return x && y ? { ...read, x, y, rev: readAt, locked: isLocked, changed: self, undone } : null;
  }, [self, sight, look, kind, width, height, kept, readAt, isLocked, unreadable]);
  const highlight = useMapLights(store, self);
  const personKey = refKey(p.person);
  // Before anything is drawn, so that the map and the boxes never disagree.
  useLayoutEffect(
    () => store.dispatch({ type: "place", key: personKey, place }),
    [store, personKey, place],
  );
  const dragged = useMapState(store, ({ drag }) => drag?.to);
  const moved = place && dragged ? placeFields(place, dragged) : undefined;

  const blocks = (now?.answers ?? []).flatMap((answer, i) => {
    const schema = schemaOf(refOf(answer));
    if (!now || !schema) return [];
    const key = recordKey(editTo(refOf(answer), {}));
    const { record, limits } = answer.before;
    const values = {
      ...record.fields,
      ...now.asked[i]?.fields,
      ...(answer === self ? moved : undefined),
    };
    const isKept = (name: string) => isFailed || isStillThere(answer, name);
    const liveAvailability =
      !isFailed && answer.after !== null
        ? (answer.after.availability ?? NO_AVAILABILITY)
        : answer.before.availability;
    const fields = schema.fields.filter(
      ({ name }) =>
        Object.hasOwn(values, name) || Object.hasOwn(liveAvailability ?? NO_AVAILABILITY, name),
    );
    const typed = rawErrors[key] ?? {};
    const baseline = { baseline: record.fields, values, dirtyFields: new Set<string>() };
    const invalid = validateDraft(
      { ...schema, fields },
      baseline,
      limits,
      liveAvailability,
      answer.before.member_capabilities,
    );
    const errors = Object.entries({ ...invalid, ...typed }).filter(([name]) => isKept(name));
    const changed = new Set([
      ...Object.keys(fieldsFor(draft, refOf(answer))),
      ...Object.keys(typed),
    ]);
    const [name, reason] = errors[0] ?? [];
    const label = fields.find((field) => field.name === name)?.label;
    return {
      key,
      schema,
      answer,
      values,
      errors: Object.fromEntries(errors),
      changed: [...changed],
      kept: [...changed].filter(isKept),
      reason: (isFailed ? null : answer.error) ?? (label ? `${label}: ${reason}` : null),
    };
  });
  const reason = blocks.find((block) => block.reason !== null)?.reason ?? null;
  const isShown = (edit: RecordEdit) => blocks.some(({ key }) => key === recordKey(edit));
  const elsewhere = countFields(draft.filter((edit) => !isShown(edit)));
  // While a member is on its way back, its edits are the only ones left, and still count.
  const changes =
    elsewhere + blocks.flatMap((block) => block.kept).length ||
    blocks.flatMap((block) => block.changed).length;
  const canSave = isRead && reason === null && own.some(isAny);
  // A save can fail after its changes were discarded, and then there is nothing left to tell.
  if (saveState.kind === "error" && now && changes === 0) setSaveState({ kind: "idle" });

  const { onUnsavedChange, onSaving } = p.edits;
  const halfTyped = blocks.some(({ key }) => Object.keys(rawErrors[key] ?? {}).length > 0);
  useEffect(() => {
    onUnsavedChange("typed", halfTyped);
    return () => onUnsavedChange("typed", false);
  }, [onUnsavedChange, halfTyped]);

  useEffect(() => {
    if (!saving) return;
    onSaving(true);
    return () => onSaving(false);
  }, [onSaving, saving]);

  const onRawError = (key: string, field: string, error: string | null) =>
    setRawErrors((prev) => {
      const { [field]: old = null, ...rest } = prev[key] ?? {};
      if (old === error) return prev;
      return { ...prev, [key]: error === null ? rest : { ...rest, [field]: error } };
    });

  const dropRawErrors = (key: string, fields: readonly string[]) => {
    if (fields.length === 0) return;
    setRawErrors((prev) => {
      const current = prev[key];
      if (!current) return prev;
      const dropSet = new Set(fields);
      const next = Object.fromEntries(Object.entries(current).filter(([k]) => !dropSet.has(k)));
      return Object.keys(next).length === Object.keys(current).length
        ? prev
        : { ...prev, [key]: next };
    });
  };

  const save = async (edits: Edits) => {
    setSaveState({ kind: "saving" });
    try {
      const staged = await stageEdits(client, projectId, rev, edits);
      const next = revisionOf(await commitEdit(client, projectId, staged), rev + 1);
      setSaved({ rev, as: next, edits: asked });
      store.dispatch({ type: "saved", edits: asked, saved: { key: refKey(p.person), as: next } });
      // Stays locked until the new version is known, so that nothing is typed into the old one.
      await onCommitted(next);
      setSaveState({ kind: "idle" });
      const description = `${count(countFields(edits), "change")} to ${p.name}.`;
      p.onNotify({ title: `Saved as ${formatVersionLabel(next)}`, description, type: "success" });
    } catch (err) {
      setSaveState({ kind: "error", message: whyNotSaved(err) });
      if (parseErrorPayload(err).code === "REVISION_CONFLICT") void onCommitted(rev + 1);
    }
  };

  // Only what After shows is saved. If it can't be shown at all, every edit is.
  useEffect(() => {
    if (saveState.kind !== "waiting") return;
    // Nobody has seen what these edits do in a newer version.
    if (saveState.rev !== headRev) setSaveState({ kind: "error", message: whyNotSaved(MOVED_ON) });
    else if (updating) return;
    else if (!canSave) setSaveState({ kind: "idle" });
    else {
      const shown = isFailed ? asked : answers.map((a) => editTo(refOf(a), a.edits));
      void save(shown.filter(isAny));
    }
  });

  if (!now && unreadable === null) return <p className="wb-empty">Loading…</p>;
  const problem = !p.linked && blocks[0] ? linkProblem(blocks[0].answer) : undefined;
  const notice =
    saveState.kind === "error" ? (
      <SlimAlert tone="danger" title="Not saved.">
        {saveState.message}
      </SlimAlert>
    ) : reason !== null && changes > 0 ? (
      <SlimAlert tone="warning" title="Can't be saved.">
        {reason}
      </SlimAlert>
    ) : elsewhere > 0 ? (
      <HeldNotice changes={elsewhere} />
    ) : null;

  return (
    <form
      id={id}
      className="crt-inspector crt-map-editor"
      // The browser would refuse a value that was already past its limit; validateDraft allows it.
      noValidate
      aria-label={`Changes to ${p.name}`}
      aria-busy={refreshing || undefined}
      onSubmit={(e) => {
        e.preventDefault();
        if (!editCap.editable || locked || !canSave) return;
        p.edits.onBeforeCommit(() => setSaveState({ kind: "waiting", rev }), undefined, statusRef);
      }}
    >
      {!editCap.editable && (
        <SlimAlert tone="warning" title="Can't be changed.">
          {editCap.reason}
        </SlimAlert>
      )}
      {unreadable !== null && (
        <SlimAlert tone="danger" title="This record can't be read.">
          {unreadable}
        </SlimAlert>
      )}
      {blocks.map(({ key, schema, answer, values, errors }, i) => (
        <section key={key} className="crt-map-block" aria-labelledby={`${id}-${i}`}>
          <div className="crt-map-way">
            <h4 id={`${id}-${i}`} className="crt-map-heading crt-voice-names">
              {i === 0 ? "On the map" : "In battle"}
            </h4>
            {i === 0 && p.canCompare && (
              <ShownSide store={store} onGone={() => statusRef.current?.focus()} />
            )}
            {i > 0 && (
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => p.onOpenRecord(refOf(answer))}
              >
                Open record
              </Button>
            )}
          </div>
          <RecordChange
            schema={schema}
            preview={problem === undefined ? answer : withoutProblem(answer)}
            failed={isFailed ? preview.message : null}
            updating={updating}
            values={values}
            names={now?.names ?? NO_NAMES}
            pictures={{ client, projectId, rev: now?.rev ?? rev }}
            errors={errors}
            source="you"
            highlight={i === 0 ? highlight : undefined}
            locked={!editCap.editable || locked}
            waiting={editCap.editable && locked}
            saved={false}
            savedAt={saved && now && now.rev >= saved.as ? saved.as : undefined}
            onChange={(field, value) => {
              if (!editCap.editable || locked) return;
              if (saveState.kind === "error") setSaveState({ kind: "idle" });
              const ref = refOf(answer);
              const base = isReplacementMemberField(schema, values, field)
                ? undefined
                : (fieldsFor(kept, ref)[field] ?? answer.before.record.fields[field]);
              const clearFields = [
                ...dependentFieldsToClear(
                  answer.before.availability,
                  field,
                  value,
                  answer.before.record.fields,
                  schema,
                ),
                ...cleanMemberEditsOnOrderChange(schema, field, values[field], value),
              ];
              store.dispatch({ type: "change", ref, field, value, base, clearFields });
              dropRawErrors(key, clearFields);
            }}
            onClearField={(field) => {
              if (!editCap.editable || locked) return;
              if (saveState.kind === "error") setSaveState({ kind: "idle" });
              const ref = refOf(answer);
              const base = fieldsFor(kept, ref)[field] ?? answer.before.record.fields[field];
              const clearFields = [
                field,
                ...dependentFieldsToClear(
                  answer.before.availability,
                  field,
                  base,
                  answer.before.record.fields,
                  schema,
                ),
                ...cleanMemberEditsOnOrderChange(schema, field, values[field], base),
              ];
              store.dispatch({ type: "clearField", ref, fields: clearFields });
              dropRawErrors(key, clearFields);
            }}
            onRawError={(field, error) => onRawError(key, field, error)}
            others={(shared) =>
              now?.answers[0] && (
                <SharedPeople
                  client={client}
                  projectId={projectId}
                  rev={now.rev}
                  shared={shared}
                  person={now.answers[0]}
                  onPick={p.onPickOther}
                />
              )
            }
            epoch={epoch}
          />
        </section>
      ))}
      {problem !== undefined && <p className="crt-map-problem">{problem}</p>}
      {p.foot &&
        (editCap.editable || refreshing || notice) &&
        createPortal(
          <SaveFooter
            form={id}
            notice={notice}
            changes={changes}
            refreshing={refreshing}
            saving={saving}
            locked={locked}
            canSave={canSave}
            statusRef={statusRef}
            onDiscard={() => store.dispatch({ type: "discard" })}
            saved={
              p.onLoadLatest && p.savedAs === headRev
                ? { as: formatVersionLabel(headRev), onLoad: p.onLoadLatest }
                : undefined
            }
          />,
          p.foot,
        )}
    </form>
  );
}
