import { useLayoutEffect, useRef } from "react";
import { Part, type PartLinks, Text } from "./Part";
import { type Fact, NOT_THERE, factInWords, isChanged, readingInWords } from "./facts";
import "./factList.css";

interface LineProps {
  readonly fact: Fact;
  readonly compared: boolean;
  readonly links?: PartLinks;
  /** As in `readingInWords`. */
  readonly side?: string;
}

/** A label, then one quiet value, or what it is now and after. */
function Line({ fact, compared, links, side }: LineProps) {
  const changed = compared ? isChanged(fact) : undefined;
  return (
    <Part
      field={fact.opens ?? null}
      text={side ? readingInWords(fact, side) : factInWords(fact)}
      links={links}
      className="crt-fact-line"
      changed={changed}
    >
      {fact.label && (
        <span className="crt-fact-label">
          {fact.label}
          {side && <span className="crt-sr-only">{changed ? `: ${side}` : ":"}</span>}{" "}
        </span>
      )}
      {changed && (
        <span className="crt-fact-now">
          <span>{fact.now ?? NOT_THERE}</span> <span aria-hidden="true">→</span>{" "}
          <span className="crt-sr-only">{side ? ", after " : "to "}</span>
        </span>
      )}
      <Text changed={changed}>{fact.after ?? NOT_THERE}</Text>
    </Part>
  );
}

/** A key that stays the same while a fact changes. */
function keysOf(facts: readonly Fact[]): readonly string[] {
  const seen = new Map<string, number>();
  return facts.map(({ label, opens, now, after }) => {
    const name = JSON.stringify([label, opens ?? (label ? null : (now ?? after))]);
    const count = seen.get(name) ?? 0;
    seen.set(name, count + 1);
    return `${name}${count}`;
  });
}

interface SmallerProps extends Omit<LineProps, "fact"> {
  readonly facts: readonly Fact[];
}

function Smaller({ facts, ...shared }: SmallerProps) {
  const keys = keysOf(facts);
  return (
    <span className="crt-fact-more">
      {facts.map((fact, i) => (
        <Line key={keys[i]} fact={fact} {...shared} />
      ))}
    </span>
  );
}

export interface FactListProps {
  readonly facts: readonly Fact[];
  /** True once there is an After to compare with, so what stays the same is quieter. */
  readonly compared?: boolean;
  /** Missing when nothing can be changed. */
  readonly links?: PartLinks;
  readonly outOfDate?: boolean;
  /** As in `readingInWords`. */
  readonly side?: string;
}

const isAnyChanged = (fact: Fact): boolean => isChanged(fact) || (fact.more ?? []).some(isChanged);

/** What it is after, smaller facts too, to tell when it changes. */
const readingOf = (fact?: Fact) =>
  JSON.stringify([fact?.after, ...(fact?.more ?? []).map(({ label, after }) => [label, after])]);

/** The height of the fade at an edge, as in factList.css. */
const FADE = 18;

function bringIntoView(box: HTMLElement, { offsetTop, offsetHeight }: HTMLElement) {
  const above = offsetTop - FADE - box.scrollTop;
  const below = offsetTop + offsetHeight + FADE - box.scrollTop - box.clientHeight;
  if (above < 0 || below > 0) box.scrollTop = offsetTop - (box.clientHeight - offsetHeight) / 2;
}

/** Fades the edges past which there are more lines. */
function markEdges(box: HTMLElement) {
  const above = box.scrollTop > 0;
  const below = box.scrollTop + box.clientHeight < box.scrollHeight - 1;
  box.dataset.more = [above && "above", below && "below"].filter(Boolean).join(" ");
}

/** What changes, one line for each thing, in columns that line up. */
export function FactList({ facts, compared = false, links, outOfDate, side }: FactListProps) {
  const list = useRef<HTMLUListElement>(null);
  const keys = keysOf(facts);
  const readings = new Map(keys.map((key, i) => [key, readingOf(facts[i])]));
  /** What each line said last time. Null until it is first shown. */
  const before = useRef<ReadonlyMap<string, string> | null>(null);
  useLayoutEffect(() => {
    const box = list.current;
    if (!box) return;
    // The list keeps its height, so what just changed could be out of sight.
    const last = before.current;
    const latest = facts.findIndex((fact, i) => {
      const key = keys[i] ?? "";
      return last?.has(key) ? last.get(key) !== readings.get(key) : isAnyChanged(fact);
    });
    before.current = readings;
    const row = compared ? box.children[latest] : undefined;
    if (row instanceof HTMLElement && box.scrollHeight > box.clientHeight) bringIntoView(box, row);
    markEdges(box);
  });
  return (
    <ul
      ref={list}
      className="crt-facts"
      data-out-of-date={outOfDate || undefined}
      onScroll={({ currentTarget }) => markEdges(currentTarget)}
    >
      {facts.map((fact, i) => (
        <li key={keys[i]} className="crt-fact" data-unlabelled={!fact.label || undefined}>
          <Line fact={fact} compared={compared} links={links} side={side} />
          {fact.more && fact.more.length > 0 && (
            <Smaller facts={fact.more} compared={compared} links={links} />
          )}
        </li>
      ))}
    </ul>
  );
}
