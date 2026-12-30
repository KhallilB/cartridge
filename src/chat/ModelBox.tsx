import { Input } from "@kb.ui/react";
import { type KeyboardEvent, useId, useLayoutEffect, useRef, useState } from "react";
import type { CliModel } from "../ipc/types";
import { isComposing } from "../shell/useShortcuts";
import { Glide } from "../ui/Glide";

type List =
  | { readonly status: "idle" }
  | { readonly status: "loading" }
  | { readonly status: "failed"; readonly why: string }
  | { readonly status: "listed"; readonly models: readonly CliModel[] };

const IDLE: List = { status: "idle" };
const NONE: readonly CliModel[] = [];

export interface ModelBoxProps {
  readonly value: string;
  readonly placeholder: string;
  /** Changes with the provider, key or address. A list read for an earlier one is dropped. */
  readonly source: number;
  /** Rejects with the words to show. */
  readonly load: () => Promise<readonly CliModel[]>;
  readonly onChange: (value: string) => void;
}

/** A box that takes any model name, over the provider's list once the box has been entered. */
export function ModelBox({ value, placeholder, source, load, onChange }: ModelBoxProps) {
  const [held, setHeld] = useState({ source, list: IDLE });
  /** What was typed since entering the box. A saved name hides no rows. */
  const [query, setQuery] = useState("");
  const [active, setActive] = useState<string | null>(null);
  const id = useId();
  const chosen = useRef<HTMLDivElement>(null);
  const list = held.source === source ? held.list : IDLE;
  const models = list.status === "listed" ? list.models : NONE;
  const wanted = query.trim().toLowerCase();
  const rows = models.filter((model) => `${model.name} ${model.id}`.toLowerCase().includes(wanted));
  const at = rows.findIndex((model) => model.id === active);
  const optionId = (index: number) => `${id}-${index}`;

  useLayoutEffect(() => {
    if (list.status === "listed") chosen.current?.scrollIntoView?.({ block: "nearest" });
  }, [list.status]);

  const read = () => {
    if (list.status === "loading" || list.status === "listed") return;
    const settle = (next: List) =>
      setHeld((prev) => (prev.source === source ? { source, list: next } : prev));
    setHeld({ source, list: { status: "loading" } });
    load().then(
      (found) => settle({ status: "listed", models: found }),
      (why) => settle({ status: "failed", why: String(why) }),
    );
  };

  const pick = (model: CliModel) => {
    setQuery("");
    setActive(null);
    onChange(model.id);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (isComposing(e.nativeEvent) || rows.length === 0) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) {
      e.preventDefault();
      const next = at < 0 && step < 0 ? rows.length - 1 : (at + step + rows.length) % rows.length;
      setActive(rows[next]?.id ?? null);
      document.getElementById(optionId(next))?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    // With no row marked, Enter sends the form as in any other box.
    const marked = rows[at];
    if (e.key !== "Enter" || !marked) return;
    e.preventDefault();
    pick(marked);
  };

  return (
    <div className="crt-model-box">
      <Input
        label="Model"
        size="sm"
        role="combobox"
        aria-expanded={rows.length > 0}
        aria-controls={id}
        aria-autocomplete="list"
        aria-activedescendant={at < 0 ? undefined : optionId(at)}
        autoComplete="off"
        placeholder={placeholder}
        value={value}
        onChange={(e) => {
          setQuery(e.target.value);
          setActive(null);
          onChange(e.target.value);
        }}
        onFocus={() => {
          setQuery("");
          setActive(null);
          read();
        }}
        onKeyDown={onKeyDown}
      />
      <output className="wb-palette-meta">
        {list.status === "loading" && "Listing models…"}
        {list.status === "failed" && `${list.why} You can still type a name.`}
        {list.status === "listed" && models.length === 0 && "The provider lists no models."}
        {models.length > 0 && rows.length === 0 && "No listed model matches. Your name is kept."}
      </output>
      <div
        id={id}
        // biome-ignore lint/a11y/useSemanticElements: a select can't take a typed name.
        role="listbox"
        tabIndex={-1}
        aria-label="Listed models"
        className="crt-model-list crt-glides"
        hidden={rows.length === 0}
      >
        {rows.map((model, i) => (
          // biome-ignore lint/a11y/useKeyWithClickEvents: the box above hears the keys.
          <div
            key={model.id}
            ref={model.id === value ? chosen : undefined}
            id={optionId(i)}
            // biome-ignore lint/a11y/useSemanticElements: an option needs a select around it.
            role="option"
            tabIndex={-1}
            aria-selected={model.id === value}
            data-active={i === at || undefined}
            className="crt-mention"
            // The box keeps the keyboard.
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => pick(model)}
          >
            <span>{model.name}</span>
            {model.name !== model.id && (
              <>
                {" "}
                <span className="wb-palette-meta">{model.id}</span>
              </>
            )}
          </div>
        ))}
        <Glide to="[data-active]" className="crt-mention-mark" />
      </div>
    </div>
  );
}
