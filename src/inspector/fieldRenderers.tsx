import { Input, NumberField, Select, type SurfaceState, Switch } from "@kb.ui/react";
import { type ReactElement, useEffect, useRef, useState } from "react";
import type { FieldDescriptor, FieldType, ParseResult, RecordRef } from "../ipc/types";
import { OrderedListField } from "../outcome/OrderedListField";
import type { NameEntry } from "../outcome/model";
import {
  type FieldValue,
  formatBytes,
  formatPointer,
  isNumberKind,
  parseBytesText,
  parsePointerText,
  resolveIntBounds,
  scaledRawToDisplay,
} from "./model";

export type FieldRendererProps = {
  readonly field: FieldDescriptor;
  readonly value: FieldValue;
  readonly base?: FieldValue;
  readonly names?: readonly NameEntry[];
  readonly error?: string;
  readonly readOnly: boolean;
  readonly onChange: (next: FieldValue) => void;
  readonly onRawError?: (name: string, err: string | null) => void;
  readonly onJump?: (target: RecordRef, label?: string) => void;
  readonly linkableSchemas?: ReadonlySet<string>;
  readonly surfaceState?: SurfaceState;
};
export type FieldRenderer = (props: FieldRendererProps) => ReactElement;

const MONO = { control: "crt-voice-counts" };

function ParsedInput(args: {
  readonly p: FieldRendererProps;
  readonly format: (v: FieldValue) => string;
  readonly description: string;
  readonly parse: (t: string) => ParseResult<FieldValue>;
}) {
  const { p, format, description, parse } = args;
  const formatted = format(p.value);
  const [text, setText] = useState(formatted);
  const [prev, setPrev] = useState(formatted);
  const [err, setErr] = useState<string | null>(null);
  const lastEmittedRef = useRef<string | null>(null);
  if (prev !== formatted) {
    setPrev(formatted);
    if (lastEmittedRef.current !== formatted) {
      setText(formatted);
      setErr(null);
    }
    lastEmittedRef.current = null;
  }
  const { onRawError } = p;
  const { name } = p.field;
  const onRawErrorRef = useRef(onRawError);
  useEffect(() => {
    onRawErrorRef.current = onRawError;
  }, [onRawError]);
  // A value from elsewhere replaces half-typed text, so its error goes too.
  useEffect(() => {
    if (err === null) onRawErrorRef.current?.(name, null);
  }, [err, name]);
  // Unmounting drops half-typed text, so clear any orphaned raw error.
  useEffect(() => () => onRawErrorRef.current?.(name, null), [name]);
  return (
    <Input
      label={p.field.label}
      value={text}
      size="sm"
      classNames={MONO}
      surfaceState={p.surfaceState}
      description={description}
      readOnly={p.readOnly || p.field.constraints.readonly}
      error={err ?? p.error}
      onBlur={() => {
        if (!err) setText(formatted);
      }}
      onChange={(e) => {
        const next = e.currentTarget.value;
        setText(next);
        const res = parse(next);
        setErr(res.ok ? null : res.error);
        p.onRawError?.(p.field.name, res.ok ? null : res.error);
        if (res.ok) {
          lastEmittedRef.current = format(res.value);
          p.onChange(res.value);
        }
      }}
    />
  );
}

function NumberBox(p: FieldRendererProps) {
  const [drawn, setDrawn] = useState(0);
  const { field, value, error, readOnly, onChange, surfaceState } = p;
  const b = resolveIntBounds(field);
  const { kind } = field.field_type;
  const num = isNumberKind(value.kind) && typeof value.value === "number" ? value.value : null;
  return (
    <NumberField
      key={drawn}
      label={field.label}
      size="sm"
      classNames={{ input: "crt-voice-counts" }}
      value={num}
      min={b?.min}
      max={b?.max}
      readOnly={readOnly || field.constraints.readonly}
      error={error}
      surfaceState={surfaceState}
      onValueChange={(n) => n !== null && isNumberKind(kind) && onChange({ kind, value: n })}
      // A minus left on its own isn't a value, and kbui would keep showing it.
      onBlur={({ target }) => {
        if (target instanceof HTMLInputElement && target.value.trim() === "-") setDrawn(drawn + 1);
      }}
    />
  );
}
const renderInt: FieldRenderer = (p) => <NumberBox {...p} />;

function ScaledIntBox(p: FieldRendererProps) {
  const { field, value, base, error, readOnly, onChange, surfaceState } = p;
  if (field.field_type.kind !== "scaled_int" || value.kind !== "scaled_int") {
    return <span className="crt-voice-counts">—</span>;
  }
  const spec = field.field_type;
  const displayOf = (v?: FieldValue): number | null => {
    if (v?.kind !== "scaled_int") return null;
    if (v.value.display != null) return v.value.display;
    if (v.value.raw != null) return scaledRawToDisplay(v.value.raw, spec);
    return null;
  };
  const display = displayOf(value);
  if (display === null && value.value.raw != null && value.value.raw > spec.raw_max) {
    return (
      <div className="crt-scaled-raw-wrap">
        <div className="crt-scaled-raw" aria-label={`${field.label}: raw ${value.value.raw}`}>
          <span className="crt-voice-counts">{value.value.raw}</span>
          <span className="crt-scaled-raw-note crt-voice-reads">
            Raw value above {spec.raw_max}, shown as stored
          </span>
        </div>
        {error && (
          <p className="crt-bitset-error crt-voice-reads" role="alert">
            {error}
          </p>
        )}
      </div>
    );
  }
  const baseDisplay = displayOf(base);
  const min = Math.max(0, field.constraints.min ?? 0);
  const max = Math.min(spec.display_max, field.constraints.max ?? spec.display_max);
  return (
    <NumberField
      label={field.label}
      size="sm"
      classNames={{ input: "crt-voice-counts" }}
      value={display}
      min={min}
      max={max}
      readOnly={readOnly || field.constraints.readonly}
      error={error}
      surfaceState={surfaceState}
      onValueChange={(n) => {
        if (n === null) return;
        // Returning to baseline display keeps exact raw bytes untouched.
        if (base?.kind === "scaled_int" && baseDisplay === n) onChange(base);
        else onChange({ kind: "scaled_int", value: { display: n } });
      }}
    />
  );
}

function BitsetField(p: FieldRendererProps) {
  const { field, value, error, readOnly, onChange } = p;
  if (field.field_type.kind !== "bitset" || value.kind !== "bitset") {
    return <span className="crt-voice-counts">—</span>;
  }
  const { bits, min_selected: minSel, max_selected: maxSel } = field.field_type;
  const mask = value.value >>> 0;
  const isReadOnly = readOnly || field.constraints.readonly;
  const selected = bits.filter((flag) => ((mask >>> flag.bit) & 1) === 1).length;
  const rangeHint =
    minSel != null && maxSel != null
      ? ` (${minSel}–${maxSel})`
      : minSel != null
        ? ` (at least ${minSel})`
        : maxSel != null
          ? ` (at most ${maxSel})`
          : "";
  return (
    <fieldset className="crt-bitset" aria-label={field.label}>
      <div className="crt-bitset-summary crt-voice-counts">
        {selected} of {bits.length} selected{rangeHint}
      </div>
      <div className="crt-bitset-grid">
        {bits.map((flag) => {
          const checked = ((mask >>> flag.bit) & 1) === 1;
          return (
            <Switch
              key={flag.bit}
              label={flag.label}
              description={flag.description ?? undefined}
              size="sm"
              checked={checked}
              readOnly={isReadOnly}
              disabled={isReadOnly}
              onCheckedChange={(next) => {
                // Preserve undeclared/reserved bits outside the declared flag set.
                const updated = next
                  ? (mask | (1 << flag.bit)) >>> 0
                  : (mask & ~(1 << flag.bit)) >>> 0;
                onChange({ kind: "bitset", value: updated });
              }}
            />
          );
        })}
      </div>
      {error && (
        <p className="crt-bitset-error crt-voice-reads" role="alert">
          {error}
        </p>
      )}
    </fieldset>
  );
}

export const FIELD_RENDERERS: Readonly<Record<FieldType["kind"], FieldRenderer>> = {
  u8: renderInt,
  u16: renderInt,
  u32: renderInt,
  i8: renderInt,
  i16: renderInt,
  i32: renderInt,
  scaled_int: (p) => <ScaledIntBox {...p} />,
  bitset: (p) => <BitsetField {...p} />,
  list: (p) => <OrderedListField {...p} />,
  bool: ({ field, value, error, readOnly, onChange }) => (
    <Switch
      label={field.label}
      size="sm"
      checked={value.kind === "bool" && value.value}
      error={error}
      readOnly={readOnly || field.constraints.readonly}
      disabled={readOnly || field.constraints.readonly}
      onCheckedChange={(v) => onChange({ kind: "bool", value: v })}
    />
  ),
  text: ({ field, value, error, readOnly, onChange, surfaceState }) => (
    <Input
      label={field.label}
      size="sm"
      surfaceState={surfaceState}
      value={value.kind === "text" ? value.value : ""}
      error={error}
      readOnly={readOnly || field.constraints.readonly}
      description={
        field.field_type.kind === "text"
          ? `Up to ${field.field_type.max_len} characters`
          : undefined
      }
      onChange={(e) => onChange({ kind: "text", value: e.currentTarget.value })}
    />
  ),
  pointer: (p) => (
    <ParsedInput
      p={p}
      format={(v) => (v.kind === "pointer" ? formatPointer(v.value) : "0x00000000")}
      description="An address in the game, in hex"
      parse={parsePointerText}
    />
  ),
  entity_ref: ({ field, value }) => (
    <Input
      label={field.label}
      size="sm"
      value={value.kind === "entity_ref" ? value.value : ""}
      readOnly
    />
  ),
  enum: ({ field, value, error, readOnly, onChange, surfaceState }) => (
    <Select
      label={field.label}
      surfaceState={surfaceState}
      value={value.kind === "enum" ? value.value : null}
      error={error}
      options={(field.field_type.kind === "enum" ? field.field_type.variants : []).map((v) => ({
        value: v,
        label: v,
      }))}
      readOnly={readOnly || field.constraints.readonly}
      disabled={readOnly || field.constraints.readonly}
      container={document.body}
      onValueChange={(v) => v !== null && onChange({ kind: "enum", value: v })}
    />
  ),
  bytes: (p) => {
    const len = p.field.field_type.kind === "bytes" ? p.field.field_type.len : 0;
    return (
      <ParsedInput
        p={p}
        format={(v) => (v.kind === "bytes" ? formatBytes(v.value) : "")}
        description={`${len} bytes, in hex`}
        parse={(t) => parseBytesText(t, len)}
      />
    );
  },
};
