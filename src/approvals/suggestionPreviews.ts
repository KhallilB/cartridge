import type { StudioClient } from "../ipc/client";
import type { PreviewRecord } from "../outcome/model";
import { type AskPreview, previewEdits } from "../outcome/usePreview";
import { recordKey } from "./adjustments";

type Records = readonly PreviewRecord[];

/** Who goes first: what a person just changed, then the map they look at, then every other card. */
export type Rank = "card" | "map" | "edited";
const RANKS: readonly Rank[] = ["card", "map", "edited"];

interface Waiting {
  readonly question: string;
  readonly rank: number;
  readonly ask: () => Promise<Records>;
  readonly isWanted: () => boolean;
  readonly give: (answer: Promise<Records>) => void;
}

/** How long one can take before the next is asked. Its answer still counts. */
const LIMIT_MS = 30_000;
/** How many answers are kept, the newest. */
const KEPT = 200;

/** One at a time, as each reads the whole game before a person's own next preview. */
function createLine() {
  const answers = new Map<string, Promise<Records>>();
  let waiting: readonly Waiting[] = [];
  let isBusy = false;
  const goOn = () => {
    if (isBusy) return;
    // What nobody wants any more is never asked, and never answered.
    waiting = waiting.filter(({ isWanted }) => isWanted());
    const [next] = waiting;
    if (!next) return;
    isBusy = true;
    const { question } = next;
    const answer = next.ask();
    answers.set(question, answer);
    for (const old of [...answers.keys()].slice(0, -KEPT)) answers.delete(old);
    for (const each of waiting) if (each.question === question) each.give(answer);
    waiting = waiting.filter((each) => each.question !== question);
    let isOver = false;
    const end = () => {
      clearTimeout(limit);
      if (isOver) return;
      isOver = true;
      isBusy = false;
      goOn();
    };
    const limit = setTimeout(end, LIMIT_MS);
    // One that failed can be asked again.
    answer.then(end, () => {
      answers.delete(question);
      end();
    });
  };
  return (asked: Omit<Waiting, "give">): Promise<Records> => {
    const known = answers.get(asked.question);
    if (known) return known;
    return new Promise((give) => {
      const at = waiting.findIndex(({ rank }) => rank < asked.rank);
      const before = waiting.slice(0, at < 0 ? undefined : at);
      waiting = [...before, { ...asked, give }, ...waiting.slice(before.length)];
      goOn();
    });
  };
}

const lines = new WeakMap<StudioClient, ReturnType<typeof createLine>>();

/** Asks what a suggestion does, once for all that show it. Answers nothing once it isn't wanted. */
export const askAs =
  (rank: Rank): AskPreview =>
  async (client, projectId, rev, edits, members, isWanted) => {
    const line = lines.get(client) ?? createLine();
    lines.set(client, line);
    // Records shows the open one first, which is the same question.
    const sorted = [...edits].sort((a, b) => (recordKey(a) < recordKey(b) ? -1 : 1));
    const answer = await line({
      question: JSON.stringify([projectId, rev, sorted, members]),
      rank: RANKS.indexOf(rank),
      ask: () => previewEdits(client, projectId, rev, sorted, members),
      isWanted,
    });
    return edits.flatMap((edit) => answer[sorted.indexOf(edit)] ?? []);
  };
