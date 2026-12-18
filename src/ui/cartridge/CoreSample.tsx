import type { CSSProperties } from "react";
import type { CoreSampleRidge } from "./geometry";

export interface CoreSampleProps {
  readonly side: "left" | "right";
  readonly ridges: readonly CoreSampleRidge[];
  readonly showFineDetail: boolean;
}

export function CoreSample({ side, ridges, showFineDetail }: CoreSampleProps) {
  const userCount = ridges.filter((r) => r.provenance === "user").length;
  const agentCount = ridges.length - userCount;
  const label =
    ridges.length === 0
      ? "Core sample: no revisions yet"
      : `Core sample (${side}): ${ridges.length} revisions (${userCount} user, ${agentCount} agent)`;

  return (
    <fieldset
      className={`crt-core-sample crt-core-sample--${side}`}
      aria-label={label}
      data-side={side}
      data-detail={showFineDetail ? "full" : "compact"}
    >
      {ridges.map((ridge) => {
        const style: CSSProperties = { backgroundColor: ridge.cssColor };
        return (
          <div
            key={ridge.id}
            className="crt-ridge"
            data-provenance={ridge.provenance}
            style={style}
          >
            {showFineDetail && ridge.provenance === "user" && (
              <span className="crt-ridge-cuts" aria-hidden="true" />
            )}
            {ridge.provenance === "agent" && (
              <span className="crt-ridge-split" aria-hidden="true" />
            )}
          </div>
        );
      })}
    </fieldset>
  );
}
