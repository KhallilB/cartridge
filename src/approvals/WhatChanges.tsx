import { Button, Disclosure } from "@kb.ui/react";
import { type ReactNode, useMemo, useState } from "react";
import { ReadFailure } from "../hex/ReadFailure";
import type { StudioClient } from "../ipc/client";
import { FactList } from "../outcome/FactList";
import { type Fact, readingInWords } from "../outcome/facts";
import { useSettled } from "../outcome/useSettled";
import { type BytePlace, isOutside, writtenBy } from "./bytePlaces";
import { type BytePatch, type PatchPart, count } from "./model";
import { useBytesAt } from "./useBytesAt";
import "./whatChanges.css";

/** More parts than this start folded, so a long suggestion stays short. */
const SHOWN_AT_FIRST = 8;
const NOT_READ_YET = "…";
/** A longer name, or a number this many bytes long, doesn't fit on one line in a narrow card. */
const LONG_NAME = 40;
const LONG_NUMBER = 4;

type Bytes = readonly number[];

/** One whole number, lowest byte first. */
function numberIn(bytes: Bytes, canBeNegative: boolean): number {
  const number = bytes.reduceRight((sum, byte) => sum * 256 + byte, 0);
  const isNegative = canBeNegative && (bytes.at(-1) ?? 0) >= 0x80;
  return isNegative ? number - 256 ** bytes.length : number;
}

interface Part extends PatchPart {
  readonly place: BytePlace;
}

/** One read for each offset, lowest first and long enough for every number there. */
function toRead(parts: readonly Part[], romSize: number | undefined): readonly BytePlace[] {
  const lengths = new Map<number, number>();
  for (const { number, place } of parts)
    if (number && !isOutside(place, romSize))
      lengths.set(place.offset, Math.max(place.length, lengths.get(place.offset) ?? 0));
  return [...lengths]
    .map(([offset, length]) => ({ offset, length }))
    .sort((a, b) => a.offset - b.offset);
}

const isLong = ({ name, number, place }: Part) =>
  name.length > LONG_NAME || (number && place.length >= LONG_NUMBER);

/** Says something Cartridge read, unlike the rest, where only the agent's name says what it is. */
const isReading = ({ number, place }: Part, romSize: number | undefined) =>
  number || isOutside(place, romSize);

const unchanging = (label: string, text: string): Fact => ({ label, now: text, after: text });

/** For screen readers. Each fact is on screen as well, so a saved one isn't announced. */
function SpokenFacts({ facts }: { readonly facts: readonly Fact[] }) {
  const waiting = facts.some(({ now }) => now === NOT_READ_YET);
  const announced = useSettled(
    waiting ? null : facts.map((fact) => readingInWords(fact, "now")).join(". "),
  );
  return <output className="crt-sr-only">{announced}</output>;
}

export interface WhatChangesProps {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  /** The version it was made for. */
  readonly rev: number;
  readonly patches: readonly BytePatch[];
  /** What the agent says each patch is, in the same order. */
  readonly parts: readonly PatchPart[];
  readonly romSize: number | undefined;
  readonly saved: boolean;
  /** False once the game has moved on, when only After still says something. */
  readonly compare: boolean;
}

/** What each part of a suggestion does, with its numbers read from the game and never the agent. */
export function WhatChanges(p: WhatChangesProps) {
  const { client, projectId, rev, patches, saved } = p;
  const compare = p.compare && client !== undefined;
  // The game may have shrunk since a saved suggestion fitted in it.
  const romSize = saved ? undefined : p.romSize;
  const [showAll, setShowAll] = useState(false);
  const { parts, written, first, rest } = useMemo(() => {
    const placed = patches.flatMap(({ offset, bytes }, i): Part[] => {
      const part = p.parts[i];
      return part ? [{ ...part, place: { offset, length: bytes.length } }] : [];
    });
    const reads = (part: Part) => Number(isReading(part, romSize));
    const parts = [...placed].sort((a, b) => reads(b) - reads(a));
    return {
      parts,
      written: writtenBy(patches),
      first: toRead(parts.slice(0, SHOWN_AT_FIRST), romSize),
      rest: toRead(parts.slice(SHOWN_AT_FIRST), romSize),
    };
  }, [patches, p.parts, romSize]);
  const start = useBytesAt(client, projectId, rev, first, compare);
  const more = useBytesAt(client, projectId, rev, rest, compare && showAll);
  const failed = compare ? (start.failed ?? (showAll ? more.failed : null)) : null;

  const factsOf = (some: readonly Part[], { bytes }: typeof start): readonly Fact[] =>
    some.map(({ name, number, canBeNegative, place }) => {
      if (isOutside(place, romSize)) return unchanging(name, "Outside the game");
      if (!number) return unchanging(name, saved ? "Changed" : "Changes");
      const after = String(numberIn(written(place), canBeNegative));
      const was = bytes.get(place.offset);
      if (!compare || was === null) return unchanging(name, `Set to ${after}`);
      const now = was && String(numberIn(was.slice(0, place.length), canBeNegative));
      return { label: name, now: now ?? NOT_READ_YET, after };
    });
  const shown = factsOf(parts.slice(0, SHOWN_AT_FIRST), start);
  const opened = showAll ? factsOf(parts.slice(SHOWN_AT_FIRST), more) : [];
  const hidden = parts.length - SHOWN_AT_FIRST;
  const facts = [...shown, ...opened];
  const readings = parts.filter((part) => isReading(part, romSize)).length;
  const claims = facts.slice(readings);
  const caption = saved ? "Before" : "Now";
  const spoken = (facts: readonly Fact[], from: number) =>
    facts.filter((_, i) => parts[from + i]?.number);

  return (
    <div className="crt-what-changes" data-long={parts.some(isLong) || undefined}>
      <p className="crt-agent-words">
        The agent's description and names. Cartridge can't check them for this game.
      </p>
      {readings > 0 && (
        <div className="crt-result" data-state={saved ? "committed" : "proposed"}>
          {compare && first.length > 0 && (
            <p className="crt-what-sides">From the game: {caption} → After</p>
          )}
          <FactList facts={facts.slice(0, readings)} compared side={caption.toLowerCase()} />
        </div>
      )}
      {failed !== null && (
        <ReadFailure
          title={`${caption} can't be read.`}
          message={failed}
          onRetry={() => {
            start.retry();
            more.retry();
          }}
        />
      )}
      {claims.length > 0 && (
        <div className="crt-agent-says">
          <p className="crt-what-sides">
            {readings > 0 ? "The agent also says:" : "The agent says:"}
          </p>
          <FactList facts={claims} />
        </div>
      )}
      {hidden > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded={showAll}
          onClick={() => setShowAll(!showAll)}
        >
          {showAll ? "Show fewer parts" : `Show ${count(hidden, "more part")}`}
        </Button>
      )}
      {/* Apart, so opening the rest doesn't say the first ones again. */}
      {compare && !saved && first.length > 0 && <SpokenFacts facts={spoken(shown, 0)} />}
      {compare && !saved && showAll && rest.length > 0 && (
        <SpokenFacts facts={spoken(opened, SHOWN_AT_FIRST)} />
      )}
    </div>
  );
}

/** Closed at first, as few people want the bytes. What is inside is only read once it opens. */
export function ShowBytes({ children }: { readonly children: ReactNode }) {
  return (
    <Disclosure className="crt-value-details crt-show-bytes">
      <Disclosure.Trigger>Show bytes</Disclosure.Trigger>
      <Disclosure.Panel>{children}</Disclosure.Panel>
    </Disclosure>
  );
}
