import { Input, Select } from "@kb.ui/react";
import { useState } from "react";
import type { CliModel, ModelList } from "../ipc/types";

type List =
  | { readonly status: "idle" }
  | { readonly status: "loading" }
  | { readonly status: "failed"; readonly why: string }
  | ({ readonly status: "listed" } & ModelList);

const IDLE: List = { status: "idle" };
const NONE: readonly CliModel[] = [];

export interface ModelBoxProps {
  readonly value: string;
  readonly placeholder: string;
  /** Changes with the provider, key or address. A list read for an earlier one is dropped. */
  readonly source: number;
  /** Rejects with the words to show. */
  readonly load: () => Promise<ModelList>;
  readonly onChange: (value: string) => void;
}

/** A box that takes any model name, and the provider's list once the box has been entered. */
export function ModelBox({ value, placeholder, source, load, onChange }: ModelBoxProps) {
  const [held, setHeld] = useState({ source, list: IDLE });
  const list = held.source === source ? held.list : IDLE;
  const models = list.status === "listed" ? list.models : NONE;

  const read = () => {
    if (list.status === "loading" || list.status === "listed") return;
    const settle = (next: List) =>
      setHeld((prev) => (prev.source === source ? { source, list: next } : prev));
    setHeld({ source, list: { status: "loading" } });
    load().then(
      (found) => settle({ status: "listed", ...found }),
      (why) => settle({ status: "failed", why: String(why) }),
    );
  };

  return (
    <div className="crt-model-box">
      <Input
        label="Model"
        size="sm"
        autoComplete="off"
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onFocus={read}
      />
      <output className="wb-palette-meta">
        {list.status === "loading" && "Listing models…"}
        {list.status === "failed" && `${list.why} You can still type a name.`}
        {list.status === "listed" && models.length === 0 && "The provider lists no models."}
        {list.status === "listed" &&
          list.partial &&
          "Not every model is listed. You can type any name."}
      </output>
      {models.length > 0 && (
        <Select
          label="Listed models"
          placeholder="Pick a model"
          options={models.map(({ id, name }) => ({
            value: id,
            label: name === id ? id : `${name} (${id})`,
          }))}
          value={models.some(({ id }) => id === value) ? value : null}
          onValueChange={(next) => next !== null && onChange(next)}
        />
      )}
    </div>
  );
}
