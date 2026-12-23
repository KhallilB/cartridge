import { Fragment, useId, useMemo } from "react";
import { formatOffset } from "../hex/hexModel";
import { formatBytes } from "../inspector/model";
import type { StudioClient } from "../ipc/client";
import { type BytePlace, type ShownPlace, bytesIn, firstBytes, placesIn } from "./bytePlaces";
import { type BytePatch, type ProposalRejectReason, count } from "./model";
import { useBytesAt } from "./useBytesAt";
import "../outcome/result.css";
import "./byteChange.css";

/** Across the whole suggestion. The rest is counted in words. */
const SHOWN_BYTES = 64;
/** Fits twice, side by side, in a card 280px wide. */
const ROW_BYTES = 4;
const NOTHING: readonly BytePlace[] = [];

const WHY_CLOSED: Readonly<Record<ProposalRejectReason, string>> = {
  stale: "The game changed after this was suggested",
  expired: "This suggestion expired",
  invalid: "Part of this suggestion can't be read",
  consumed: "This suggestion is closed",
};

interface SideProps {
  readonly caption: string;
  /** Null while they are being read. */
  readonly bytes: readonly number[] | null;
  readonly length: number;
  /** What was there before, to mark what differs. */
  readonly was?: readonly number[];
}

function Side({ caption, bytes, length, was }: SideProps) {
  const rows = Array.from({ length: Math.ceil(length / ROW_BYTES) }, (_, row) => row * ROW_BYTES);
  return (
    <figure
      className="crt-result-side"
      aria-label={caption}
      aria-busy={bytes === null || undefined}
    >
      <figcaption>{caption}</figcaption>
      <div className="crt-voice-counts">
        {rows.map((start) => (
          <div key={start} className="crt-byte-row">
            {bytes?.slice(start, start + ROW_BYTES).map((byte, i) => {
              const at = start + i;
              const text = formatBytes([byte]);
              return (
                <Fragment key={at}>
                  {i > 0 && " "}
                  {was && was[at] !== byte ? <mark>{text}</mark> : text}
                </Fragment>
              );
            })}
          </div>
        ))}
      </div>
    </figure>
  );
}

const whereIs = ({ offset, length }: ShownPlace) =>
  offset === 0
    ? `${count(length, "byte")} at the start of the game`
    : `${count(length, "byte")}, starting ${count(offset, "byte")} into the game`;

export interface ByteChangeProps {
  readonly client: StudioClient | undefined;
  readonly projectId: string;
  /** The version it was made for. */
  readonly rev: number;
  readonly patches: readonly BytePatch[];
  readonly saved: boolean;
  /** Why it can't be approved any more, or null when it can be or was. */
  readonly closed: ProposalRejectReason | null;
}

/** The bytes a suggestion writes, beside what is there in the version it was made for. */
export function ByteChange({ client, projectId, rev, patches, saved, closed }: ByteChangeProps) {
  const id = useId();
  const { places, shown, ranges } = useMemo(() => {
    const shown = firstBytes(patches, SHOWN_BYTES);
    const ranges = shown.map(({ offset, after }) => ({ offset, length: after.length }));
    return { places: placesIn(patches), shown, ranges };
  }, [patches]);
  const before = useBytesAt(client, projectId, rev, closed ? NOTHING : ranges);
  const caption = saved ? "Before" : "Now";
  const why = closed ? WHY_CLOSED[closed] : before === null ? `${caption} can't be read` : null;

  const more = bytesIn(places) - bytesIn(ranges);
  const morePlaces = places.length - shown.length;
  const same = shown.reduce(
    (sum, { after }, i) => sum + after.filter((byte, at) => before?.[i]?.[at] === byte).length,
    0,
  );
  return (
    <div className="crt-byte-change" data-state={saved ? "committed" : "proposed"}>
      {why && <p className="crt-proposal-summary">{`${why}, so only After is shown.`}</p>}
      {shown.map((place, i) => (
        // biome-ignore lint/a11y/useSemanticElements: a fieldset would announce a form.
        <div key={place.offset} role="group" aria-labelledby={`${id}-${i}`}>
          <p id={`${id}-${i}`} className="crt-byte-place">
            {whereIs(place)} <span className="crt-voice-counts">{formatOffset(place.offset)}</span>
          </p>
          <div className="crt-result" data-split={!why || undefined}>
            {!why && (
              <>
                <Side caption={caption} bytes={before?.[i] ?? null} length={place.after.length} />
                <span className="crt-result-arrow" aria-hidden="true">
                  →
                </span>
              </>
            )}
            <Side
              caption="After"
              bytes={place.after}
              length={place.after.length}
              was={before?.[i]}
            />
          </div>
        </div>
      ))}
      {more > 0 && (
        <p className="crt-proposal-summary">
          {`${count(more, "more byte")}${morePlaces > 0 ? `, including ${count(morePlaces, "more place")}` : ""}`}
        </p>
      )}
      {same > 0 && (
        <p className="crt-proposal-summary">
          {`${count(same, "byte")} shown here ${same === 1 ? "stays" : "stay"} the same.`}
        </p>
      )}
    </div>
  );
}
