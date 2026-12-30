import { Button, Input, Select } from "@kb.ui/react";
import { useEffect, useRef, useState } from "react";
import type { CliModel, ModelList } from "../ipc/types";

type List =
  | { readonly status: "idle" }
  | { readonly status: "loading" }
  | { readonly status: "failed"; readonly why: string }
  | ({ readonly status: "listed" } & ModelList);

const IDLE: List = { status: "idle" };
const NONE: readonly CliModel[] = [];

function arrived({ models, partial }: ModelList): string {
  const count = models.length;
  const said = count
    ? `${count} ${count === 1 ? "model" : "models"} listed.`
    : "The provider lists no models.";
  return partial ? `${said} Not every model is listed. You can type any name.` : said;
}

export interface ModelBoxProps {
  readonly value: string;
  readonly placeholder: string;
  /** Changes with the provider, key or address. A list read for an earlier one is dropped. */
  readonly source: number;
  /** False where reading could send a typed key to a typed address: then only the button reads. */
  readonly readsOnEntry: boolean;
  /** Rejects with the words to show. */
  readonly load: () => Promise<ModelList>;
  readonly onChange: (value: string) => void;
}

/** A box that takes any model name, and the provider's list once that has been read. */
export function ModelBox(props: ModelBoxProps) {
  const { value, placeholder, source, readsOnEntry, load, onChange } = props;
  const input = useRef<HTMLInputElement>(null);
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

  // A save can allow reading on entry while the box already has the focus.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only that change counts.
  useEffect(() => {
    if (readsOnEntry && list.status === "idle" && document.activeElement === input.current) read();
  }, [readsOnEntry]);

  return (
    <div className="crt-model-box">
      <Input
        ref={input}
        label="Model"
        size="sm"
        autoComplete="off"
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        // A failed read is only tried again when asked.
        onFocus={() => readsOnEntry && list.status === "idle" && read()}
      />
      {(list.status === "failed" || (list.status === "idle" && !readsOnEntry)) && (
        <Button
          type="button"
          variant="secondary"
          size="sm"
          onClick={() => {
            read();
            input.current?.focus();
          }}
        >
          List models
        </Button>
      )}
      <output className="wb-palette-meta">
        {list.status === "loading" && "Listing models…"}
        {list.status === "failed" && `${list.why} You can still type a name.`}
        {list.status === "listed" && arrived(list)}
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
