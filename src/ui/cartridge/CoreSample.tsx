import type { CSSProperties } from "react";
import { type CoreSampleRidge, describeProvenance } from "./geometry";

export interface CoreSampleProps {
  readonly side: "left" | "right";
  readonly ridges: readonly CoreSampleRidge[];
  readonly showFineDetail: boolean;
}

export function CoreSample({ side, ridges, showFineDetail }: CoreSampleProps) {
  const label =
    ridges.length === 0
      ? "Version history: nothing yet"
      : `Version history (${side}): ${ridges.length} ${ridges.length === 1 ? "version" : "versions"} (${describeProvenance(ridges)})`;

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
