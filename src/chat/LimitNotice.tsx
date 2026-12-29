import { useState } from "react";
import type { PlanLimit } from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import { limitToWarnOf, noticeWords } from "./usage";

/** Warns beside the message box that a plan limit is nearly or wholly used. */
export function LimitNotice({ limits }: { readonly limits: readonly PlanLimit[] }) {
  const now = Date.now();
  const near = limitToWarnOf(limits, now);
  const words = near && noticeWords(near, now);
  // Changes only for another limit, or once it is all used, so a new percent isn't read out.
  const about = near ? `${near.minutes} ${near.model} ${near.usedPercent >= 100}` : "";
  const [said, setSaid] = useState({ about: "", text: "" });
  if (said.about !== about) {
    setSaid({ about, text: [words?.used, words?.resets].filter(Boolean).join(" ") });
  }
  return (
    <>
      <output className="crt-sr-only">{said.text}</output>
      {words && (
        <SlimAlert tone="warning" isQuiet title={words.used}>
          {words.resets}
        </SlimAlert>
      )}
    </>
  );
}
