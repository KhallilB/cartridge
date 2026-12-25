import { Input, NumberField, Select, type SurfaceState, Switch } from "@kb.ui/react";
import { type ReactElement, useEffect, useRef, useState } from "react";
import type { FieldDescriptor, FieldType, ParseResult } from "../ipc/types";
import {
  type FieldValue,
  formatBytes,
  formatPointer,
  isNumberKind,
  parseBytesText,
  parsePointerText,
  resolveIntBounds,
} from "./model";

export type FieldRendererProps = {
  readonly field: FieldDescriptor;
  readonly value: FieldValue;
  readonly error?: string;
  readonly readOnly: boolean;
  readonly onChange: (next: FieldValue) => void;
  readonly onRawError?: (name: string, err: string | null) => void;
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
  // A value from elsewhere replaces half-typed text, so its error goes too.
  useEffect(() => {
    if (err === null) onRawError?.(name, null);
  }, [err, name, onRawError]);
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

export const FIELD_RENDERERS: Readonly<Record<FieldType["kind"], FieldRenderer>> = {
  u8: renderInt,
  u16: renderInt,
  u32: renderInt,
  i8: renderInt,
  i16: renderInt,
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
