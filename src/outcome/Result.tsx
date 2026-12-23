import { useEffect, useState } from "react";
import type { Outcome, OutcomePart, OutcomePiece } from "./model";

/** What pressing or pointing at a part of the result does to the value behind it. */
export interface PartLinks {
  /** The value's name, or null when it can't be changed here. */
  readonly labelOf: (field: string) => string | null;
  readonly pointed: string | null;
  readonly onPoint: (field: string | null) => void;
  readonly onOpen: (field: string) => void;
}

interface PartProps {
  readonly part: OutcomePart;
  /** The same part before the change. */
  readonly was?: OutcomePart;
  readonly links?: PartLinks;
  readonly className: string;
}

function Part({ part: { text, field }, was, links, className }: PartProps) {
  const shared = {
    className: `crt-result-part ${className}`,
    "data-same": was?.text === text || undefined,
  };
  const label = field === null ? null : links?.labelOf(field);
  if (!links || field === null || !label) return <span {...shared}>{text}</span>;
  return (
    <button
      type="button"
      {...shared}
      data-pointed={links.pointed === field || undefined}
      aria-label={`${text}, change ${label.toLowerCase()}`}
      onPointerEnter={() => links.onPoint(field)}
      onPointerLeave={(e) => e.currentTarget === document.activeElement || links.onPoint(null)}
      onFocus={() => links.onPoint(field)}
      onBlur={() => links.onPoint(null)}
      onClick={() => links.onOpen(field)}
    >
      {text}
    </button>
  );
}

interface PieceProps {
  readonly piece: OutcomePiece;
  readonly was?: OutcomePiece;
  readonly links?: PartLinks;
  readonly titleClass: string;
}

function Piece({ piece, was, links, titleClass }: PieceProps) {
  return (
    <>
      <Part part={piece.title} was={was?.title} links={links} className={titleClass} />
      {piece.details.map((detail, i) => (
        <Part
          // biome-ignore lint/suspicious/noArrayIndexKey: a detail is known only by its place.
          key={i}
          part={detail}
          was={was?.details[i]}
          links={links}
          className="crt-voice-counts"
        />
      ))}
    </>
  );
}

interface SideProps {
  readonly caption: string;
  /** Null when this side can't be shown. */
  readonly outcome: Outcome | null;
  readonly was?: Outcome;
  readonly links?: PartLinks;
  readonly outOfDate?: boolean;
  readonly updating?: boolean;
}

function Side({ caption, outcome, was, links, outOfDate, updating }: SideProps) {
  return (
    <figure
      className="crt-result-side"
      aria-label={caption}
      aria-busy={updating || undefined}
      data-out-of-date={outOfDate || undefined}
    >
      <figcaption>
        <span>{caption}</span>
        {outOfDate && (
          <>
            , <span>not updated</span>
          </>
        )}
      </figcaption>
      {outcome ? (
        <>
          <div className="crt-result-main">
            <Piece
              piece={outcome.main}
              was={was?.main}
              links={links}
              titleClass="crt-result-title crt-voice-names"
            />
          </div>
          {outcome.members.map((member, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a member is known only by its place.
            <div key={i} className="crt-result-member">
              <Piece piece={member} was={was?.members[i]} links={links} titleClass="" />
            </div>
          ))}
        </>
      ) : (
        <p>Can't show this yet</p>
      )}
    </figure>
  );
}

const inWords = ({ main, members }: Outcome) =>
  [main, ...members]
    .map(({ title, details }) => [title, ...details].map(({ text }) => text).join(" "))
    .join(", ");

/** Long enough to outlast typing a number or stepping through several. */
const SETTLE_MS = 600;

/** The latest text, once it has stopped changing. */
function useSettled(text: string): string {
  const [settled, setSettled] = useState("");
  useEffect(() => {
    const timer = setTimeout(() => setSettled(text), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [text]);
  return settled;
}

export interface ResultProps {
  readonly now: Outcome;
  readonly after: Outcome | null;
  /** True once a change has an After, or a reason it can't be shown. */
  readonly split: boolean;
  readonly saved: boolean;
  readonly outOfDate: boolean;
  readonly updating: boolean;
  /** Missing when nothing can be changed. */
  readonly links?: PartLinks;
}

/** What a record looks like in the game: one picture, or Now and After once something changes. */
export function Result({ now, after, split, saved, outOfDate, updating, links }: ResultProps) {
  const announced = useSettled(split && after && links ? `After: ${inWords(after)}` : "");
  return (
    <section className="crt-result" aria-label="Result" data-split={split || undefined}>
      {split ? (
        <>
          <Side caption={saved ? "Before" : "Now"} outcome={now} />
          <span className="crt-result-arrow" aria-hidden="true">
            →
          </span>
          <Side
            caption="After"
            outcome={after}
            was={now}
            links={links}
            outOfDate={outOfDate}
            updating={updating}
          />
        </>
      ) : (
        <Side
          caption={links ? "Select anything to change it" : "Now"}
          outcome={now}
          links={links}
        />
      )}
      <output className="crt-sr-only">{announced}</output>
    </section>
  );
}
