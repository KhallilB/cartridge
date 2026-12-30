import type { PlanLimit, PlanUsage, StudioEvent } from "../ipc/types";

/** The newest known of one agent's plan. Held in memory only. */
export interface Plan {
  readonly status: PlanUsage["status"];
  /** The last numbers read, kept while a later read fails. */
  readonly limits: readonly PlanLimit[];
}

const isSame = (a: PlanLimit) => (b: PlanLimit) => a.minutes === b.minutes && a.model === b.model;

/** A minute apart is still the same reset. */
const SAME_RESET = 60;

/** Which of two reports of one limit to show, as either can land last. */
function newest(old: PlanLimit, next: PlanLimit, now: number): PlanLimit {
  // A number from before a reset says nothing of the time after it.
  if (old.resetsAt === null || (next.resetsAt === null && hasReset(old, now))) return next;
  const resetsAt = next.resetsAt ?? old.resetsAt;
  const apart = resetsAt - old.resetsAt;
  if (Math.abs(apart) > SAME_RESET) return apart > 0 ? next : old;
  // Use only grows until the limit starts over.
  return { ...next, resetsAt, usedPercent: Math.max(old.usedPercent, next.usedPercent) };
}

/** The one among `others` that is surely this limit. Two of no known length look alike. */
function counterpart(limit: PlanLimit, its: readonly PlanLimit[], others: readonly PlanLimit[]) {
  const found = others.filter(isSame(limit));
  return its.filter(isSame(limit)).length === 1 && found.length === 1 ? found[0] : undefined;
}

/** A limit keeps its row. Old numbers count only if a reply came during the read. */
export function afterRead(
  plan: Plan | undefined,
  found: PlanUsage,
  now: number,
  isCrossed: boolean,
): Plan {
  const before = plan?.limits ?? [];
  if (found.status !== "limits") {
    return { status: found.status, limits: found.status === "no_plan_limit" ? [] : before };
  }
  const row = (limit: PlanLimit) => {
    const at = before.findIndex(isSame(limit));
    return at < 0 ? before.length : at;
  };
  const limits = found.limits.map((next) => {
    // Otherwise the account or its plan may have changed since.
    const old = isCrossed ? counterpart(next, found.limits, before) : undefined;
    return old ? newest(old, next, now) : next;
  });
  return { status: found.status, limits: limits.sort((a, b) => row(a) - row(b)) };
}

/** Puts what a reply named over the plan. Naming nothing means nothing new. */
export function afterReply(
  plan: Plan | undefined,
  named: readonly PlanLimit[],
  now: number,
): Plan | undefined {
  if (named.length === 0) return plan;
  const before = plan?.limits ?? [];
  const limits = before.map((old) => {
    const told = counterpart(old, before, named);
    return told ? newest(old, told, now) : old;
  });
  const added = named.filter((limit) => !before.some(isSame(limit)));
  return { status: "limits", limits: [...limits, ...added] };
}

/** A new chat, or a failure that took the chat with it. */
export function endsChat({ kind, payload }: StudioEvent): boolean {
  if (kind === "agent.chat_cleared") return true;
  return (
    kind === "agent.error" && (payload as { chat_ended?: unknown } | null)?.chat_ended === true
  );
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
