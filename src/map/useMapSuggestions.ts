import { useEffect, useMemo, useSyncExternalStore } from "react";
import { type AdjustmentStore, adjustedEdits } from "../approvals/adjustments";
import {
  type RecordEdit,
  evaluateProposal,
  parseProposalPayload,
  recordEditsIn,
} from "../approvals/model";
import { useExpiry } from "../approvals/useExpiry";
import { stagedByPlayer } from "../approvals/versionActions";
import type { StudioClient } from "../ipc/client";
import type { EntitySchema, ProposalSummary } from "../ipc/types";
import type { PreviewRecord, RecordRef, RecordView } from "../outcome/model";
import { keepLastGood, memberFields, previewEdits } from "../outcome/usePreview";
import { type MapLook, type MapMark, type Square, isOn, markKey, refKey } from "./look";
import { changedMark, inWords, sameSquare } from "./place";

/** What a suggestion does to one person on the open map. */
export interface MapSuggestion {
  readonly proposalId: string;
  readonly key: string;
  /** Where they stand and where it puts them. Null when that isn't on this map. */
  readonly from: Square | null;
  readonly to: Square | null;
  /** As it would have them. Someone it takes away is still where they stand. */
  readonly mark: MapMark;
}

type Records = readonly PreviewRecord[];
const NO_RECORDS: ReadonlyMap<string, Records> = new Map();
const NO_SUGGESTIONS: readonly MapSuggestion[] = [];

/** Who on this map a suggestion changes, once it is known what comes of it. */
export function suggestionsOn(
  look: MapLook,
  proposalId: string,
  records: Records,
): readonly MapSuggestion[] {
  const isThis = (map: RecordRef) => refKey(map) === refKey(look.map);
  const squareOn = ({ outcome, shared }: RecordView): Square | null => {
    const at = outcome?.place;
    const isHere = at && (isThis(at.map) || shared?.records.some(isThis)) && isOn(look, at);
    return isHere ? { x: at.x, y: at.y } : null;
  };
  /** Whoever it is here. Shared with another map, they go by another name, but on the same square. */
  const markOf = (key: string, from: Square | null) => {
    const known = look.marks.find((mark) => markKey(mark) === key);
    if (known || !from) return known;
    const there = look.marks.filter((mark) => mark.kind === "person" && sameSquare(mark, from));
    return there.length === 1 ? there[0] : undefined;
  };
  // Put back to what the game has, a record doesn't change.
  const changed = records.filter(({ edits }) => Object.keys(edits).length > 0);
  const placed = changed.flatMap((record): readonly MapSuggestion[] => {
    const { schema_id, entity_id: id, before, after } = record;
    if (!after?.outcome) return [];
    const ref = { schema_id, id };
    const [from, to] = [squareOn(before), squareOn(after)];
    const at = to ?? from;
    if (!at) return [];
    const { picture, title } = after.outcome.main;
    const mark = markOf(refKey(ref), before.shared ? from : null);
    const key = mark ? markKey(mark) : refKey(ref);
    const known = mark && changedMark(mark, at, { changed: record });
    const other = { kind: "person", record: ref, leads_to: null, note: null } as const;
    const looks = picture ? { picture } : {};
    return [
      { proposalId, key, from, to, mark: known ?? { ...other, name: title.text, ...at, ...looks } },
    ];
  });
  // A record without a place of its own can be behind someone here, or several.
  const others = new Set(
    changed.flatMap(({ schema_id, entity_id: id, before, after }) =>
      after && !before.outcome?.place ? [refKey({ schema_id, id })] : [],
    ),
  );
  const isBehind = (mark: MapMark) =>
    mark.linked && others.has(refKey(mark.linked)) && !placed.some((s) => s.key === markKey(mark));
  const behind = look.marks
    .filter(isBehind)
    .map((mark) => ({ proposalId, key: markKey(mark), from: mark, to: mark, mark }));
  return [...placed, ...behind];
}

/** How long values have to stay as they are before they are asked about again. */
const ASK_MS = 80;
/** How long an answer waits for others to be drawn with, as each time draws the whole panel. */
const TELL_MS = 100;
/** How long one can take before the next is asked. Its answer still counts. */
const LIMIT_MS = 30_000;

/** What a suggestion asks by now. */
interface Asked {
  readonly question: string;
  readonly edits: readonly RecordEdit[];
  /** Changed on its card, so it goes first, but only once that rests. */
  readonly isAdjusted: boolean;
  isReady: boolean;
  timer?: ReturnType<typeof setTimeout>;
}
/** What came of a question. One that failed is asked again once the kinds of record are read again. */
type Answer =
  | "waits"
  | { readonly found: Records }
  | { readonly failedWith: readonly EntitySchema[] };

/** The one on its way for each client, as each reads the whole game before your own next one. Also
 * a map that is closed, or of an older version, can still have one. */
const onItsWay = new WeakMap<StudioClient, Promise<void>>();

/** Works out what suggestions do in one version of the game, one at a time, each question once. */
function createReader(client: StudioClient, projectId: string, rev: number) {
  let records = NO_RECORDS;
  const answers = new Map<string, Answer>();
  const latest = new Map<string, Asked>();
  const listeners = new Set<() => void>();
  let wanted: readonly string[] = [];
  let schemas: readonly EntitySchema[] = [];
  let isGoing = false;
  let telling: ReturnType<typeof setTimeout> | undefined;
  const tell = () => {
    clearTimeout(telling);
    telling = undefined;
    for (const listener of listeners) listener();
  };
  /** Keeps what is known of one. A refused value leaves them where the card still shows them. */
  const keep = (id: string) => {
    const answer = answers.get(latest.get(id)?.question ?? "");
    if (typeof answer !== "object" || !("found" in answer)) return;
    records = new Map(records).set(id, keepLastGood(answer.found, records.get(id) ?? []));
  };
  const next = () => {
    const isDue = ({ isReady, question }: Asked) => {
      const answer = answers.get(question);
      const hasFailed = typeof answer === "object" && "failedWith" in answer;
      return isReady && (!answer || (hasFailed && answer.failedWith !== schemas));
    };
    const due = wanted.flatMap((id) => {
      const asked = latest.get(id);
      return asked && isDue(asked) ? [{ id, ...asked }] : [];
    });
    return due.find(({ isAdjusted }) => isAdjusted) ?? due[0];
  };
  const ask = async (id: string, question: string, edits: readonly RecordEdit[]) => {
    const askedWith = schemas;
    answers.set(question, "waits");
    try {
      const found = await previewEdits(client, projectId, rev, edits, memberFields(askedWith));
      answers.set(question, { found });
      if (latest.get(id)?.question === question) keep(id);
    } catch {
      answers.set(question, { failedWith: askedWith });
    }
    if (!next()) tell();
    else telling ??= setTimeout(tell, TELL_MS);
  };
  const go = async () => {
    if (isGoing) return;
    isGoing = true;
    for (;;) {
      // Another reader can have been let through first.
      for (let other = onItsWay.get(client); other; other = onItsWay.get(client)) await other;
      const due = next();
      if (!due) break;
      const turn = new Promise<void>((done) => {
        const end = () => {
          clearTimeout(limit);
          if (onItsWay.get(client) === turn) onItsWay.delete(client);
          done();
        };
        const limit = setTimeout(end, LIMIT_MS);
        void ask(due.id, due.question, due.edits).then(end);
      });
      onItsWay.set(client, turn);
      await turn;
    }
    isGoing = false;
  };
  return {
    get: () => records,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    /** Asks for these from here on, in this order, and for no others. */
    want(waiting: readonly Waiting[], kinds: readonly EntitySchema[]) {
      wanted = waiting.map(({ id }) => id);
      schemas = kinds;
      for (const { id, edits } of waiting) {
        const question = `${id} ${JSON.stringify(edits)}`;
        const last = latest.get(id);
        if (last?.question === question) continue;
        clearTimeout(last?.timer);
        const isAdjusted = last !== undefined;
        const isKnown = typeof answers.get(question) === "object";
        const asked: Asked = { question, edits, isAdjusted, isReady: isKnown || !isAdjusted };
        latest.set(id, asked);
        if (isKnown) {
          keep(id);
          tell();
        } else if (isAdjusted)
          asked.timer = setTimeout(() => {
            asked.isReady = true;
            void go();
          }, ASK_MS);
      }
      void go();
    },
  };
}

interface Waiting {
  readonly id: string;
  readonly edits: readonly RecordEdit[];
}
/** The suggestions for someone on this map, and then those that could still bring someone to it. */
function whoMayShow({ marks }: MapLook, waiting: readonly Waiting[]) {
  const here = new Set(
    marks.flatMap(({ record, linked }) =>
      [record, linked].flatMap((ref) => (ref ? refKey(ref) : [])),
    ),
  );
  const kinds = new Set(marks.flatMap(({ record }) => record?.schema_id ?? []));
  const isHere = ({ edits }: Waiting) =>
    edits.some(({ schemaId: schema_id, entityId: id }) => here.has(refKey({ schema_id, id })));
  const mayCome = ({ edits }: Waiting) =>
    kinds.size === 0 || edits.some(({ schemaId }) => kinds.has(schemaId));
  return [
    waiting.filter(isHere),
    waiting.filter((each) => !isHere(each) && mayCome(each)),
  ] as const;
}

interface Source {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly proposals: readonly ProposalSummary[];
  /** What the person changed in each, which moves its outline too. */
  readonly adjustments: AdjustmentStore;
  readonly schemas: readonly EntitySchema[];
  /** The open map, only while it is of the latest version. */
  readonly look: MapLook | null;
}

/** What the agent suggests for the open map, without what you staged by saving. */
export function useMapSuggestions(source: Source): readonly MapSuggestion[] {
  const { client, projectId, headRev, proposals, adjustments, schemas, look } = source;
  const ends = proposals
    .filter(({ status, expires_at }) => status === "pending" && expires_at * 1000 > Date.now())
    .map(({ expires_at }) => expires_at);
  const next = ends.length > 0 ? Math.min(...ends) : null;
  useExpiry(next);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the next end moves on once one expired.
  const waiting = useMemo(
    () =>
      proposals
        .filter((p) => !stagedByPlayer(p) && evaluateProposal(p, headRev).eligible)
        .map((p) => ({ id: p.id, edits: recordEditsIn(parseProposalPayload(p.patch_json)) }))
        .filter(({ edits }) => edits.length > 0),
    [proposals, headRev, next],
  );
  const reader = useMemo(
    () => createReader(client, projectId, headRev),
    [client, projectId, headRev],
  );
  useEffect(() => {
    if (!look) return;
    const [here, others] = whoMayShow(look, waiting);
    const want = () => {
      const adjusted = ({ id, edits }: Waiting) => ({
        id,
        edits: adjustedEdits(edits, adjustments.get(id), schemas),
      });
      reader.want([...here, ...others].map(adjusted), schemas);
    };
    want();
    const unsubscribe = adjustments.subscribe(want);
    return () => {
      unsubscribe();
      reader.want([], schemas);
    };
  }, [look, reader, waiting, adjustments, schemas]);
  const records = useSyncExternalStore(reader.subscribe, reader.get);
  return useMemo(() => {
    if (!look || waiting.length === 0) return NO_SUGGESTIONS;
    return waiting.flatMap(({ id }) => suggestionsOn(look, id, records.get(id) ?? []));
  }, [look, waiting, records]);
}

/** Several of these as one text. The same again is only counted. */
export function inSentences(all: readonly string[]): string {
  const times = (words: string) => all.filter((other) => other === words).length;
  const counted = [...new Set(all)].map((words) =>
    times(words) > 1 ? `${words} (${times(words)} suggestions)` : words,
  );
  return counted.join(". ");
}

/** The same in words, on the button of whoever is meant. */
export function suggestedInWords({ from, to }: MapSuggestion): string {
  if (!to) return "The agent suggests taking them off this map";
  if (from && sameSquare(from, to)) return "The agent suggests changing them";
  return `The agent suggests moving them to ${inWords(to)}`;
}
