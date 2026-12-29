import type { PlanLimit, PlanUsage, StudioEvent } from "../ipc/types";

/** The newest known of one agent's plan. Held in memory only. */
export interface Plan {
  readonly status: PlanUsage["status"];
  /** The last numbers read, kept while a later read fails. */
  readonly limits: readonly PlanLimit[];
}

const isSame = (a: PlanLimit) => (b: PlanLimit) => a.minutes === b.minutes && a.model === b.model;

/** A limit keeps its row, so that nothing jumps. A new one goes last. */
export function afterRead(plan: Plan | undefined, found: PlanUsage): Plan {
  const before = plan?.limits ?? [];
  if (found.status !== "limits") {
    return { status: found.status, limits: found.status === "no_plan_limit" ? [] : before };
  }
  const row = (limit: PlanLimit) => {
    const at = before.findIndex(isSame(limit));
    return at < 0 ? before.length : at;
  };
  return { status: found.status, limits: [...found.limits].sort((a, b) => row(a) - row(b)) };
}

/** A new chat, or a failure that took the chat with it. */
export function endsChat({ kind, payload }: StudioEvent): boolean {
  if (kind === "agent.chat_cleared") return true;
  return (
    kind === "agent.error" && (payload as { chat_ended?: unknown } | null)?.chat_ended === true
  );
}

/** Puts what a reply named over the plan. Naming nothing means nothing new. */
export function afterReply(plan: Plan | undefined, named: readonly PlanLimit[]): Plan | undefined {
  if (named.length === 0) return plan;
  const before = plan?.limits ?? [];
  const limits = before.map((old) => {
    const told = named.filter(isSame(old));
    // Two of no known length look alike, so neither can be said to be this one.
    return told.length === 1 && before.filter(isSame(old)).length === 1 ? (told[0] ?? old) : old;
  });
  const added = named.filter((limit) => !before.some(isSame(limit)));
  return { status: "limits", limits: [...limits, ...added] };
}

/** Its numbers are from before it started over, so they no longer count. */
export function hasReset({ resetsAt }: PlanLimit, now: number): boolean {
  return resetsAt !== null && resetsAt * 1000 <= now;
}

/** The most used limit worth a warning, if any has reached 80%. */
export function limitToWarnOf(limits: readonly PlanLimit[], now: number): PlanLimit | undefined {
  return limits
    .filter((limit) => limit.usedPercent >= 80 && !hasReset(limit, now))
    .sort((a, b) => b.usedPercent - a.usedPercent)[0];
}

export function noticeWords(limit: PlanLimit, now: number) {
  const name = limitName(limit).replace(/^./, (first) => first.toLowerCase());
  const when = resetWhen(limit.resetsAt, now);
  return {
    used:
      limit.usedPercent >= 100
        ? `You've used all of your ${name}.`
        : `${limit.usedPercent}% of your ${name} is used.`,
    resets: when ? `It resets ${when}.` : undefined,
  };
}

const DAY = 24 * 60;

function length(minutes: number): string {
  if (minutes === 7 * DAY) return "Weekly";
  if (minutes === DAY) return "Daily";
  if (minutes % DAY === 0) return `${minutes / DAY}-day`;
  return minutes % 60 === 0 ? `${minutes / 60}-hour` : `${minutes}-minute`;
}

export function limitName({ minutes, model }: Pick<PlanLimit, "minutes" | "model">): string {
  const name = `${minutes ? length(minutes) : "Plan"} limit`;
  return model ? `${name} for ${model}` : name;
}

/** "at 3:40 PM" today, "Friday" within a week, else the date. Null when it isn't known. */
export function resetWhen(resetsAt: number | null, now: number, locale?: string): string | null {
  if (resetsAt === null) return null;
  const then = new Date(resetsAt * 1000);
  const midnight = (date: Date) => new Date(date).setHours(0, 0, 0, 0);
  // Rounded, as a day the clocks change isn't 24 hours.
  const days = Math.round((midnight(then) - midnight(new Date(now))) / (DAY * 60_000));
  if (days === 0) {
    const time = then.toLocaleTimeString(locale, { hour: "numeric", minute: "2-digit" });
    return `at ${time}`;
  }
  return then.toLocaleDateString(
    locale,
    days > 0 && days < 7 ? { weekday: "long" } : { month: "long", day: "numeric" },
  );
}
