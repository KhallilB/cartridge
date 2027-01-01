import { Combobox, type ComboboxOption, type ComboboxProps } from "@kb.ui/react";
import { type KeyboardEvent, useLayoutEffect, useMemo, useRef, useState } from "react";

/** Longer name lists can be searched. */
export const LONG_LIST = 15;

export interface SearchableOption {
  readonly value: string;
  readonly label: string;
  readonly detail?: string | null;
  readonly disabled?: boolean;
}

const foldCase = (text: string) => text.trim().toLowerCase();

export const formatSearchableLabel = (
  option: Pick<SearchableOption, "label" | "detail">,
): string => (option.detail ? `${option.label} — ${option.detail}` : option.label);

/** Selects the current name, so typing starts a new search. A half-typed search is left alone. */
const selectName = (input: EventTarget | null, name: string) => {
  if (!(input instanceof HTMLInputElement) || input.value !== name) return;
  if (input.selectionStart === input.selectionEnd) input.select();
};

/**
 * Two keys Combobox gets wrong. Enter with nothing highlighted would submit the form, so it picks
 * the exact name, or the only match. Escape on a closed list blanks it, so it drops a search or
 * goes on to the panel.
 */
const fixKeys = (
  event: KeyboardEvent<HTMLDivElement>,
  name: string,
  baseLabels: ReadonlyMap<string, string>,
  dropSearch: () => void,
  isSearching: boolean,
) => {
  const { target, currentTarget, key, repeat } = event;
  if (!(target instanceof HTMLInputElement)) return;
  const open = target.getAttribute("aria-expanded") === "true";
  if (key === "Enter" && open && !target.getAttribute("aria-activedescendant")) {
    event.preventDefault();
    event.stopPropagation();
    // A better match may be on its way.
    if (isSearching) return;
    const list = document.getElementById(target.getAttribute("aria-controls") ?? "");
    const matches = [...(list?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
    const query = foldCase(target.value);
    const exact = matches.filter((option) => {
      const label = option.querySelector(".kb-combobox-option-label")?.textContent ?? "";
      const base = baseLabels.get(label) ?? label;
      return foldCase(label) === query || foldCase(base) === query;
    });
    const [match, ...others] = exact.length > 0 ? exact : matches;
    if (others.length === 0) match?.click();
  }
  if (key !== "Escape" || open) return;
  event.stopPropagation();
  if (target.value !== name) {
    event.preventDefault();
    dropSearch();
    return;
  }
  currentTarget.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, repeat, bubbles: true, cancelable: true }),
  );
};

export type SearchableListProps = Pick<
  ComboboxProps,
  "label" | "error" | "readOnly" | "placeholder" | "emptyMessage" | "description"
> & {
  readonly options: readonly SearchableOption[];
  readonly value: string;
  readonly onPick: (value: string) => void;
  /** Asks for the options that match. Empty when the list is reached or its box cleared. */
  readonly onSearch?: (text: string) => void;
  /** True while `options` may still miss some. */
  readonly isSearching?: boolean;
};

/** One choice from a searchable list, showing optional secondary detail metadata per option. */
export function SearchableList({
  options,
  value,
  onPick,
  onSearch,
  isSearching = false,
  ...rest
}: SearchableListProps) {
  /** `over` is the value it was typed over. Its name can still change. */
  const [search, setSearch] = useState<{ readonly over: string; readonly text: string } | null>(
    null,
  );
  const { comboboxOptions, baseLabels } = useMemo(() => {
    const mapped: ComboboxOption[] = [];
    const byFormatted = new Map<string, string>();
    for (const option of options) {
      const formatted = formatSearchableLabel(option);
      mapped.push({
        value: option.value,
        label: formatted,
        ...(option.disabled !== undefined ? { disabled: option.disabled } : {}),
      });
      byFormatted.set(formatted, option.label);
    }
    return { comboboxOptions: mapped, baseLabels: byFormatted };
  }, [options]);

  const name = comboboxOptions.find((option) => option.value === value)?.label ?? "";
  // Leaving, or a new value, drops the search. Otherwise a cleared box would look like no value.
  if (search && search.over !== value) setSearch(null);
  const hasPicked = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const lastName = useRef(name);
  // Another text in the box ends its selection, and typing would add to the name.
  useLayoutEffect(() => {
    const isRenamed = lastName.current !== name && search === null;
    const hasFocus = document.activeElement === input.current;
    if (hasFocus && (hasPicked.current || isRenamed)) selectName(input.current, name);
    hasPicked.current = false;
    lastName.current = name;
  });
  return (
    <Combobox
      {...rest}
      ref={input}
      options={comboboxOptions}
      value={value}
      onValueChange={(next) => {
        // Clearing the search box is not a choice, and neither is the value it already has.
        if (next === null) return;
        hasPicked.current = true;
        if (next !== value) onPick(next);
      }}
      container={document.body}
      size="sm"
      inputValue={search?.text ?? name}
      onInputValueChange={(text) => {
        // The name itself is no search, and would stay when the name changes.
        setSearch(text === name ? null : { over: value, text });
        onSearch?.(text === name ? "" : text);
      }}
      onKeyDownCapture={(event) =>
        fixKeys(event, name, baseLabels, () => setSearch(null), isSearching)
      }
      onBlur={() => setSearch(null)}
      onFocus={(event) => {
        selectName(event.target, name);
        if (search === null) onSearch?.("");
      }}
      onClick={(event) => selectName(event.target, name)}
    />
  );
}
