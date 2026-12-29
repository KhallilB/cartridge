import { Progress } from "@kb.ui/react";
import type { ChatUsage, CliKind } from "../ipc/types";
import { type Plan, hasReset, limitName, resetWhen } from "./usage";

const PLAN_NAMES: Readonly<Record<CliKind, string>> = { claude_code: "Claude", codex: "Codex" };

export interface UsageSectionProps {
  /** The agent in use. Null for an API key or a local model, which have no plan here. */
  readonly kind: CliKind | null;
  /** Undefined until the first answer. */
  readonly plan: Plan | undefined;
  /** Keeps room for two limits, so that no row moves when they arrive. */
  readonly room: boolean;
  /** Null until a reply says how much the chat holds. */
  readonly tokens: ChatUsage["tokens"];
}

/** How much of the plan and of this chat is used. */
export function UsageSection({ kind, plan, room, tokens }: UsageSectionProps) {
  if (!kind && !room && !tokens) return null;
  return (
    <section className="crt-usage" aria-label="Usage">
      {(kind || room) && (
        <div className="crt-usage-plan" data-room={room || undefined}>
          {kind && (
            <>
              <p className="crt-usage-title">Your {PLAN_NAMES[kind]} plan</p>
              <Limits plan={plan} />
            </>
          )}
        </div>
      )}
      {tokens && <ChatSize {...tokens} />}
    </section>
  );
}

function ChatSize({ used, window: size }: NonNullable<ChatUsage["tokens"]>) {
  if (!size) {
    return (
      <p>
        <span className="crt-usage-title">This chat</span>{" "}
        <span className="wb-palette-meta">{used.toLocaleString()} tokens used</span>
      </p>
    );
  }
  const percent = Math.round((used / size) * 100);
  return (
    <Progress
      label="This chat"
      classNames={{ label: "crt-usage-title" }}
      value={percent}
      valueText={`${percent}% full · ${used.toLocaleString()} of ${size.toLocaleString()} tokens`}
    />
  );
}

function Limits({ plan }: { readonly plan: Plan | undefined }) {
  if (!plan) return <p>Checking…</p>;
  if (plan.status === "not_available") return <p>Usage isn't available right now.</p>;
  if (plan.status === "no_plan_limit") return <p>No plan limits on this account.</p>;
  const now = Date.now();
  return plan.limits.map((limit, row) => {
    const isOver = hasReset(limit, now);
    const when = resetWhen(limit.resetsAt, now);
    const said = [`${limit.usedPercent}% used`, when && `Resets ${when}`].filter(Boolean);
    return (
      <Progress
        // Two of no known length are told apart only by their rows, which stay put.
        key={`${limit.minutes} ${limit.model} ${row}`}
        label={limitName(limit)}
        value={isOver ? 0 : limit.usedPercent}
        valueText={isOver ? "Has reset" : said.join(" · ")}
      />
    );
  });
}
