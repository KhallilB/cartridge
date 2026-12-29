import { Progress } from "@kb.ui/react";
import type { CliKind } from "../ipc/types";
import { type Plan, limitName, resetWhen } from "./usage";

const PLAN_NAMES: Readonly<Record<CliKind, string>> = { claude_code: "Claude", codex: "Codex" };

export interface UsageSectionProps {
  /** The agent in use. Null for an API key or a local model, which have no plan here. */
  readonly kind: CliKind | null;
  /** Undefined until the first answer. */
  readonly plan: Plan | undefined;
  /** Keeps room for two limits, so that no row moves when they arrive. */
  readonly room: boolean;
}

/** How much of the plan is used. */
export function UsageSection({ kind, plan, room }: UsageSectionProps) {
  const shown = plan?.status === "no_plan_limit" ? null : kind;
  if (!shown && !room) return null;
  return (
    <section className="crt-usage" aria-label="Usage">
      <div className="crt-usage-plan" data-room={room || undefined}>
        {shown && (
          <>
            <p className="wb-palette-meta">Your {PLAN_NAMES[shown]} plan</p>
            <Limits plan={plan} />
          </>
        )}
      </div>
    </section>
  );
}

function Limits({ plan }: { readonly plan: Plan | undefined }) {
  if (!plan) return <p>Checking…</p>;
  if (plan.status === "not_available") return <p>Usage isn't available right now.</p>;
  const now = Date.now();
  return plan.limits.map((limit) => {
    const when = resetWhen(limit.resetsAt, now);
    return (
      <Progress
        key={`${limit.minutes} ${limit.model}`}
        label={limitName(limit)}
        value={Math.min(limit.usedPercent, 100)}
        valueText={[`${limit.usedPercent}% used`, when && `Resets ${when}`]
          .filter(Boolean)
          .join(" · ")}
      />
    );
  });
}
