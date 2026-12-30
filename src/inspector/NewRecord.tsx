import { Button } from "@kb.ui/react";
import { type FormEvent, useEffect, useMemo, useRef, useState } from "react";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, FieldAvailability, FieldDescriptor, FieldValue } from "../ipc/types";
import { defaultNewItem } from "../outcome/OrderedListField";
import { ValueRows, hasRow } from "../outcome/ValueRows";
import { type NameEntry, isNumbered, namesFor } from "../outcome/model";
import { useHighlight } from "../outcome/useHighlight";
import { type Names, useNames } from "../outcome/useNames";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { RefSourceContext, refsIn, useRefSource } from "./RefSource";
import { fieldValuesEqual, validateDraft } from "./model";
import { createWords } from "./reconcile";
import { type MadeSuggestion, type OnSending, ProblemNotice, useSuggest } from "./useSuggest";
import { type EditGuard, NEW_RECORD } from "./useUnsavedEdits";
import "./inspector.css";

type Values = Readonly<Record<string, FieldValue>>;

export interface NewRecordProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly rev: number;
  readonly schema: EntitySchema;
  readonly onSuggested: (made: MadeSuggestion) => void;
  readonly onSending?: OnSending;
  readonly onCancel: () => void;
  readonly onReload: () => void;
  readonly onUnsavedChange: EditGuard["onUnsavedChange"];
}

const isLink = ({ field_type: type }: FieldDescriptor) => type.kind === "entity_ref";
const isBlank = (value: FieldValue) => value.kind === "entity_ref" && !value.value.trim();

/** What a new record starts with: its template, and every link still to be chosen. */
function seedOf(schema: EntitySchema): Values {
  const template = schema.creation_template ?? {};
  return Object.fromEntries(
    schema.fields.flatMap((field) => {
      const value =
        template[field.name] ??
        (isLink(field) ? ({ kind: "entity_ref", value: "" } as const) : undefined);
      return value ? [[field.name, value] as const] : [];
    }),
  );
}

/** What a value that isn't set yet becomes when it is added. */
function firstValue(field: FieldDescriptor, names?: readonly NameEntry[]): FieldValue {
  const { field_type: type, constraints } = field;
  if (type.kind === "list") return { kind: "list", value: [] };
  return defaultNewItem({ item_type: type, item_constraints: constraints }, [], names);
}

const NO_BASE: Values = {};
const NO_NAMES: Names = new Map();

/** A form for a record that isn't in the game yet. Its owner keeps it across versions. */
export function NewRecord(p: NewRecordProps) {
  const { client, projectId, rev, onUnsavedChange } = p;
  // Only a value a person can set is asked for. The game decides the others.
  const schema = useMemo<EntitySchema>(
    () => ({ ...p.schema, fields: p.schema.fields.filter((f) => !f.constraints.readonly) }),
    [p.schema],
  );
  const [seed] = useState(() => seedOf(schema));
  const [values, setValues] = useState(seed);
  const [rawErrs, setRawErrs] = useState<Readonly<Record<string, string>>>({});
  const [startedAt] = useState(rev);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), []);

  const lists = schema.fields.flatMap(({ display }) => display?.names ?? []);
  const names = useNames(client, projectId, rev, lists) ?? NO_NAMES;
  const links = useRefSource({ client, projectId, rev, refs: refsIn(schema.fields, values) });
  const highlight = useHighlight();
  const suggestion = useSuggest(
    { client, projectId, rev },
    JSON.stringify([projectId, rev, schema.id]),
    (made) => {
      onUnsavedChange(NEW_RECORD, false);
      p.onSuggested(made);
    },
    p.onSending,
  );
  const busy = suggestion.busy !== null;

  const isChanged =
    Object.keys(rawErrs).length > 0 ||
    Object.keys(values).length !== Object.keys(seed).length ||
    Object.entries(values).some(([name, value]) => !fieldValuesEqual(seed[name], value));
  useEffect(() => {
    onUnsavedChange(NEW_RECORD, isChanged);
    return () => onUnsavedChange(NEW_RECORD, false);
  }, [onUnsavedChange, isChanged]);

  // The game says which links it needs, so one left out isn't refused here.
  const filled = Object.fromEntries(Object.entries(values).filter(([, value]) => !isBlank(value)));
  const errors = {
    ...validateDraft(schema, {
      baseline: NO_BASE,
      values: filled,
      dirtyFields: new Set(Object.keys(filled)),
    }),
    ...rawErrs,
  };
  const hasErrors = Object.keys(errors).length > 0;
  const availability = Object.fromEntries(
    schema.fields
      .filter(({ name }) => !Object.hasOwn(seed, name))
      .map((field): [string, FieldAvailability] => [
        field.name,
        {
          state: "can_be_stored",
          reason: "Not set",
          enable_action: {
            field: field.name,
            label: `Set ${field.label.toLowerCase()}`,
            impact: "",
            value: firstValue(field, namesFor(field, names, [])?.filter(isNumbered)),
          },
        },
      ]),
  );
  const unset = Object.fromEntries(
    Object.entries(availability).filter(([name]) => !Object.hasOwn(values, name)),
  );

  const problems = suggestion.problems(
    new Set(schema.fields.filter((f) => hasRow(f, unset[f.name])).map(({ name }) => name)),
  );

  const setRawError = (name: string, error: string | null) =>
    setRawErrs((prev) => {
      if ((prev[name] ?? null) === error) return prev;
      const others = Object.fromEntries(Object.entries(prev).filter(([key]) => key !== name));
      return error === null ? others : { ...others, [name]: error };
    });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy || hasErrors) return;
    void suggestion.suggest({
      kind: "entity",
      ref: createWords(schema, filled, links),
      op: "create",
      schema_id: schema.id,
      fields: filled,
    });
  };

  return (
    <form
      className="crt-inspector"
      noValidate
      onSubmit={submit}
      aria-label={`New record in ${schema.label}`}
      aria-busy={busy || undefined}
    >
      <header className="crt-inspector-bar">
        <div>
          <h3 ref={heading} tabIndex={-1} className="wb-selection-heading crt-voice-names">
            New record
          </h3>
          <span className="wb-palette-meta crt-voice-counts">
            {`${schema.label} · ${formatVersionLabel(rev)}`}
          </span>
        </div>
      </header>
      {rev !== startedAt && (
        <SlimAlert tone="info" title="The game has a newer version now.">
          What you filled in is still here. Check that its links are right.
        </SlimAlert>
      )}
      <RefSourceContext value={links}>
        <ValueRows
          schema={schema}
          base={seed}
          values={values}
          limits={{}}
          availability={unset}
          beforeAvailability={availability}
          names={names}
          pictures={{ client, projectId, rev }}
          memberTitles={[]}
          notes={[]}
          errors={{ ...problems.fields, ...errors }}
          source="you"
          locked={busy}
          waiting={busy}
          highlight={highlight}
          onChange={(name, value) => {
            setValues((prev) => ({ ...prev, [name]: value }));
            suggestion.clearField(name);
          }}
          onClearField={(name) => {
            setValues(({ [name]: _, ...others }) => others);
            setRawError(name, null);
            suggestion.clearField(name);
          }}
          onRawError={setRawError}
        />
      </RefSourceContext>
      <div className="crt-inspector-foot">
        <ProblemNotice
          problems={problems}
          conflict="What you filled in is still here. Reload, then suggest it again."
          onReload={p.onReload}
        />
        <div className="crt-inspector-bar">
          <span className="wb-palette-meta">You approve it before it is saved</span>
          <div className="crt-inspector-buttons">
            <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={p.onCancel}>
              Cancel
            </Button>
            <Button
              type="submit"
              variant="primary"
              size="sm"
              loading={busy}
              disabled={busy || hasErrors}
              focusableWhenDisabled
            >
              Suggest record
            </Button>
          </div>
        </div>
      </div>
    </form>
  );
}
