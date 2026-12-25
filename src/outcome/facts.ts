import { type Outcome, type OutcomePart, type OutcomePiece, partInWords } from "./model";

/** One line about a change. A side is null where the thing isn't there. */
export interface Fact {
  readonly label: string | null;
  readonly now: string | null;
  readonly after: string | null;
  /** The value that pressing it opens. */
  readonly opens?: string | null;
  /** Smaller facts about the same thing. */
  readonly more?: readonly Fact[];
}

/** Which parts of an outcome are shown as facts instead of side by side. */
export interface ShownAsFacts {
  readonly main: boolean;
  readonly members: boolean;
}

export const NOT_THERE = "None";

export const isChanged = ({ now, after }: Fact): boolean => now !== after;

export function factInWords(fact: Fact): string {
  const { label, now, after } = fact;
  const change = isChanged(fact) ? `${now ?? NOT_THERE} to ${after ?? NOT_THERE}` : after;
  return label ? `${label} ${change}` : `${change}`;
}

/** Keeps a label an agent wrote from running into its numbers. `side` is "now" or "before". */
export function readingInWords(fact: Fact, side: string): string {
  const { label, now, after } = fact;
  return isChanged(fact)
    ? `${label}: ${side} ${now ?? NOT_THERE}, after ${after ?? NOT_THERE}`
    : `${label}: ${after}`;
}

type Named = Pick<OutcomePart, "text" | "field" | "label">;
interface Placed {
  readonly part: Named;
  readonly place: number;
}

const sameLabel = (a: Named, b: Named) => (a.label ?? null) === (b.label ?? null);
/** False only when each is known to be a different value. */
const maySame = (a: Named, b: Named) => a.field === b.field || a.field === null || b.field === null;

/** How two parts are known to be the same thing, the surest way first. */
const SAME: readonly ((a: Placed, b: Placed) => boolean)[] = [
  ({ part: a }, { part: b }) => a.field !== null && a.field === b.field && sameLabel(a, b),
  ({ part: a }, { part: b }) => a.field !== null && a.field === b.field,
  ({ part: a }, { part: b }) => Boolean(a.label) && sameLabel(a, b),
  ({ part: a }, { part: b }) => a.text === b.text && sameLabel(a, b) && maySame(a, b),
  (a, b) => a.place === b.place && sameLabel(a.part, b.part) && maySame(a.part, b.part),
];

/** For each part of `after`, the same thing in `now`, or undefined when it wasn't there. */
export function matchParts<T extends Named>(
  now: readonly T[],
  after: readonly Named[],
): readonly (T | undefined)[] {
  const left = new Map(now.map((part, place) => [place, part]));
  const found: (T | undefined)[] = after.map(() => undefined);
  for (const same of SAME)
    for (const [place, part] of after.entries()) {
      if (found[place]) continue;
      const match = [...left].find(([was, old]) =>
        same({ part: old, place: was }, { part, place }),
      );
      if (!match) continue;
      found[place] = match[1];
      left.delete(match[0]);
    }
  return found;
}

/** One side of a fact. */
interface Line extends Named {
  readonly more: readonly Line[];
}

const lineOf = (part: OutcomePart): Line => ({ ...part, more: [] });

/** A member's title labels its first detail, unless another value is behind the title. */
function memberLine({ title, details }: OutcomePiece): Line {
  const [first, ...rest] = details;
  const isLabel = title.field === null || title.field === first?.field;
  if (!isLabel || !first) return { ...title, more: details.map(lineOf) };
  return {
    label: title.text,
    text: partInWords(first),
    field: first.field,
    more: rest.map(lineOf),
  };
}

function factOf(now: Line | undefined, after: Line | undefined): readonly Fact[] {
  const live = after ?? now;
  if (!live) return [];
  // A label that changed too stays with the old text, so the change isn't hidden.
  const old = now && (sameLabel(now, live) ? now.text : partInWords(now));
  return [
    {
      label: live.label || null,
      now: old ?? null,
      after: after?.text ?? null,
      opens: live.field,
      more: after ? compare(now?.more ?? after.more, after.more) : [],
    },
  ];
}

/** In the order things have now. A new one comes after the one it follows. */
function compare(now: readonly Line[], after: readonly Line[]): readonly Fact[] {
  const matches = matchParts(now, after);
  const rows: { now?: Line; after?: Line }[] = now.map((was) => ({
    now: was,
    after: after[matches.indexOf(was)],
  }));
  for (const [i, line] of after.entries()) {
    if (matches[i]) continue;
    const follows = rows.findIndex((row) => row.after && row.after === after[i - 1]);
    rows.splice(follows + 1, 0, { after: line });
  }
  return rows.flatMap((row) => factOf(row.now, row.after));
}

const linesOf = ({ main, members }: Outcome, shown: ShownAsFacts) => ({
  main: shown.main ? main.details.map(lineOf) : [],
  members: shown.members ? members.map(memberLine) : [],
});

/** What changes, one fact for each thing. Without an After, they say what is there now. */
export function factsOf(now: Outcome, after: Outcome | null, shown: ShownAsFacts): readonly Fact[] {
  const was = linesOf(now, shown);
  const is = linesOf(after ?? now, shown);
  return [...compare(was.main, is.main), ...compare(was.members, is.members)];
}

/** What is still shown side by side. */
export const withoutFacts = (outcome: Outcome, shown: ShownAsFacts): Outcome => ({
  ...outcome,
  main: shown.main ? { ...outcome.main, details: [] } : outcome.main,
  members: shown.members ? [] : outcome.members,
});
