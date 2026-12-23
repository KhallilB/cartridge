import { Axis } from "./axis";

export interface AgentWork {
  readonly projectId?: string | null;
  /** Records read in this turn. */
  readonly reads: number;
  /** A suggestion is waiting for the player. */
  readonly waiting: boolean;
  /** Approvals so far. One more sends the sheet in. */
  readonly taken: number;
  /** The cartridge stands higher in its dock while a newer version waits to be loaded. */
  readonly raised?: boolean;
}

export interface SheetPose {
  /** How far the sheet stands out of the cartridge's top. */
  readonly out: number;
  readonly x: number;
  readonly fill: number;
}

const SHEET_COUNT = 3;
const FIRST_OUT = 0.235;
const NEXT_OUT = 0.09;
const NEXT_X = 0.045;
const CLOSED_OUT = 0.33;
const LIFTED_OUT = 0.56;
const RAISED = 0.095;
/** Past three sheets, a new read only bumps the ones already out. */
const BUMP = 3.2;

type Leaving = "filling" | "going in" | "lifting away";

/** The clear sheets of what the agent has read or suggested. `onIn` runs as an approved one lands. */
export function createSheets(onIn: () => void) {
  const sheets = Array.from({ length: SHEET_COUNT }, () => ({
    out: new Axis(0, "arrive"),
    x: new Axis(0, "land"),
    fill: new Axis(0, "settle"),
  }));
  const fade = new Axis(1, "settle");
  const raise = new Axis(0, "land");
  let work: AgentWork = { reads: 0, waiting: false, taken: 0 };
  let leaving: Leaving | null = null;
  let inside = 0;

  const aim = () => {
    raise.target = work.raised ? RAISED : 0;
    fade.target = leaving === "lifting away" ? 0 : 1;
    sheets.forEach(({ out, x, fill }, i) => {
      const above = Math.min(work.reads, SHEET_COUNT) - 1 - i;
      const spread = leaving === null && !work.waiting && above >= 0;
      x.target = spread ? NEXT_X * above : 0;
      fill.target = leaving === "filling" || leaving === "going in" ? 1 : 0;
      if (leaving === "lifting away") out.target = LIFTED_OUT;
      else if (leaving === "going in") out.target = 0;
      else if (leaving === "filling" || work.waiting) out.target = CLOSED_OUT;
      else out.target = spread ? FIRST_OUT + NEXT_OUT * above : 0;
    });
  };

  /** Puts every sheet back inside, unseen, before the next ones come out. */
  const restart = () => {
    leaving = null;
    for (const { out, x, fill } of sheets) for (const axis of [out, x, fill]) axis.place(0);
    fade.place(1);
    aim();
  };
  const goneIn = () => {
    inside = work.taken;
    restart();
    onIn();
  };

  return {
    axes: [fade, raise, ...sheets.flatMap(({ out, x, fill }) => [out, x, fill])],
    count: () => inside,
    show(next: AgentWork) {
      const before = work;
      work = next;
      if (next.projectId !== before.projectId) {
        inside = next.taken;
        restart();
        return;
      }
      if (next.taken > before.taken) {
        if (leaving !== "going in") leaving = "filling";
      } else if (leaving === null || leaving === "lifting away") {
        if (next.waiting) leaving = null;
        else if (before.waiting) leaving = "lifting away";
      }
      if (leaving === null && !next.waiting && before.reads >= SHEET_COUNT) {
        if (next.reads > before.reads) for (const { out } of sheets) out.kick(BUMP);
      }
      aim();
    },
    advance() {
      const [front] = sheets;
      if (!front) return;
      if (leaving === "filling" && front.fill.value > 0.98) {
        leaving = "going in";
        aim();
      } else if (leaving === "going in" && front.out.value < 0.02) goneIn();
      else if (leaving === "lifting away" && fade.value < 0.02) restart();
    },
    /** Ends any journey at once, for reduced motion. */
    finish() {
      if (leaving === "lifting away") restart();
      else if (leaving !== null) goneIn();
    },
    pose: (): { sheets: SheetPose[]; sheetFade: number } => ({
      sheets: sheets.map(({ out, x, fill }) => ({
        // Follows the cartridge up, but never shows a sheet that is inside it.
        out: Math.max(0, out.value + raise.value * Math.min(1, out.value / 0.1)),
        x: x.value,
        fill: Math.min(1, Math.max(0, fill.value)),
      })),
      sheetFade: Math.min(1, Math.max(0, fade.value)),
    }),
  };
}
