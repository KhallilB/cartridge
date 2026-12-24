import { type ReactNode, useEffect, useState } from "react";
import { Sprite } from "./Sprite";
import type { Outcome, OutcomePicture, OutcomePiece } from "./model";
import type { Highlight } from "./useHighlight";
import { type PictureSource, usePictures } from "./usePictures";

/** What pressing or pointing at a part of the result does to the value behind it. */
export interface PartLinks {
  /** The value's name, or null when it can't be changed here. */
  readonly labelOf: (field: string) => string | null;
  readonly highlight: Highlight;
  /** True while a save or refresh finishes, when parts stay but open nothing. */
  readonly paused: boolean;
  readonly onOpen: (field: string) => void;
}

interface PartProps {
  readonly field: string | null;
  /** What it shows, in words. */
  readonly text: string;
  readonly links?: PartLinks;
  readonly className: string;
  /** The same as before the change. */
  readonly same?: boolean;
  readonly changed?: boolean;
  readonly children: ReactNode;
}

function Part({ field, text, links, className, same, changed, children }: PartProps) {
  const shared = {
    className: `crt-result-part ${className}`,
    "data-same": same || undefined,
    "data-changed": changed || undefined,
  };
  const label = field === null ? null : links?.labelOf(field);
  if (!links || field === null || !label) return <span {...shared}>{children}</span>;
  return (
    <button
      type="button"
      {...shared}
      data-pointed={links.highlight.has(field) || undefined}
      aria-disabled={links.paused || undefined}
      aria-label={`${text}, change ${label.toLowerCase()}`}
      onPointerEnter={() => links.highlight.onHover(field)}
      onPointerLeave={() => links.highlight.onHover(null)}
      onFocus={() => links.highlight.onFocus(field)}
      onBlur={() => links.highlight.onFocus(null)}
      onClick={() => links.paused || links.onOpen(field)}
    >
      {children}
    </button>
  );
}

/** Null when it can't be read, and undefined until it has been. */
function usePicture(source: PictureSource, { set, id }: OutcomePicture) {
  return usePictures(source.client, source.projectId, source.rev, set, [id]).get(id);
}

/** False once it is known that the picture can't be shown. */
function useIsPictured(source: PictureSource | undefined, picture: OutcomePicture | null) {
  const { client, projectId = "", rev = 0 } = source ?? {};
  const ids = picture ? [picture.id] : [];
  const pictures = usePictures(client, projectId, rev, picture?.set ?? "", ids);
  return picture !== null && pictures.get(picture.id) !== null;
}

interface PortraitProps {
  readonly picture: OutcomePicture;
  /** What it was before the change, or undefined when this isn't After. */
  readonly was?: OutcomePicture | null;
  /** Which side it is on, once there are two. */
  readonly caption: string | null;
  readonly source: PictureSource;
  readonly links?: PartLinks;
}

/** The large picture. A change shows on its frame, never on the art. */
function Portrait({ picture, was, caption, source, links }: PortraitProps) {
  const image = usePicture(source, picture);
  if (image === null) return null;
  const label = caption ? `${caption}: ${picture.label}` : picture.label;
  return (
    <Part
      field={picture.field}
      text={label}
      links={links}
      className="crt-result-picture"
      changed={was !== undefined && (was?.set !== picture.set || was.id !== picture.id)}
    >
      <Sprite image={image} scale={2} label={label} />
    </Part>
  );
}

function SmallPicture(p: { readonly picture: OutcomePicture; readonly source: PictureSource }) {
  const image = usePicture(p.source, p.picture);
  return image === null ? null : <Sprite image={image} scale={0.5} />;
}

interface PieceProps {
  readonly piece: OutcomePiece;
  /** The same piece before the change. */
  readonly was?: OutcomePiece;
  readonly links?: PartLinks;
  readonly titleClass: string;
  /** Goes inside the title, so both open the same value. */
  readonly picture?: ReactNode;
}

function Piece({ piece: { title, details }, was, links, titleClass, picture }: PieceProps) {
  return (
    <>
      <Part {...title} links={links} className={titleClass} same={was?.title.text === title.text}>
        {picture}
        {picture ? <span>{title.text}</span> : title.text}
      </Part>
      {details.map((detail, i) => (
        <Part
          // biome-ignore lint/suspicious/noArrayIndexKey: a detail is known only by its place.
          key={i}
          {...detail}
          links={links}
          className="crt-voice-counts"
          same={was?.details[i]?.text === detail.text}
        >
          {detail.text}
        </Part>
      ))}
    </>
  );
}

interface SideProps {
  readonly caption: string;
  readonly split: boolean;
  readonly pictures?: PictureSource;
  /** Null when this side can't be shown. */
  readonly outcome: Outcome | null;
  /** Why not, when that is known. */
  readonly failed?: string | null;
  readonly was?: Outcome;
  readonly links?: PartLinks;
  readonly outOfDate?: boolean;
  readonly updating?: boolean;
}

function Side(p: SideProps) {
  const { caption, pictures, outcome, failed, was, links, outOfDate, updating } = p;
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
          {pictures && outcome.main.picture && (
            <Portrait
              picture={outcome.main.picture}
              was={was?.main.picture}
              caption={p.split ? caption : null}
              source={pictures}
              links={links}
            />
          )}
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
              <Piece
                piece={member}
                was={was?.members[i]}
                links={links}
                titleClass=""
                picture={
                  pictures &&
                  member.picture && <SmallPicture picture={member.picture} source={pictures} />
                }
              />
            </div>
          ))}
        </>
      ) : (
        <div className="crt-result-failed">
          <p>Can't show this yet</p>
          {failed && <p role="alert">{failed}</p>}
        </div>
      )}
    </figure>
  );
}

const inWords = ({ main, members }: Outcome, pictured: boolean) => {
  const [first, ...rest] = [main, ...members].map(({ title, details }) =>
    [title, ...details].map(({ text }) => text).join(" "),
  );
  return [
    first,
    ...(pictured && main.picture ? [`${main.picture.label} picture`] : []),
    ...rest,
  ].join(", ");
};

/** Long enough to outlast typing a number or stepping through several. */
const SETTLE_MS = 600;

/** The latest text, once it has stopped changing. Null means wait for the next one. */
function useSettled(text: string | null): string {
  const [settled, setSettled] = useState("");
  useEffect(() => {
    if (text === null) return;
    const timer = setTimeout(() => setSettled(text), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [text]);
  return settled;
}

export interface ResultProps {
  readonly now: Outcome;
  readonly after: Outcome | null;
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  /** True once a change has an After, or a reason it can't be shown. */
  readonly split: boolean;
  readonly saved: boolean;
  /** Where the outcome's pictures are read from. Without it there are none. */
  readonly pictures?: PictureSource;
  /** A suggestion isn't decided yet, so its frame is clear. */
  readonly state: "proposed" | "committed";
  readonly outOfDate: boolean;
  readonly updating: boolean;
  /** Missing when nothing can be changed. */
  readonly links?: PartLinks;
}

/** What a record looks like in the game: one picture, or Now and After once something changes. */
export function Result(p: ResultProps) {
  const { now, after, split, outOfDate, updating, links } = p;
  const shared = { split, pictures: p.pictures };
  const pictured = useIsPictured(p.pictures, after?.main.picture ?? null);
  const news = split && after && links && !outOfDate ? `After: ${inWords(after, pictured)}` : "";
  const announced = useSettled(updating ? null : news);
  return (
    <section
      className="crt-result"
      aria-label="Result"
      data-split={split || undefined}
      data-state={p.state}
    >
      {split ? (
        <>
          <Side {...shared} caption={p.saved ? "Before" : "Now"} outcome={now} />
          <span className="crt-result-arrow" aria-hidden="true">
            →
          </span>
          <Side
            {...shared}
            caption="After"
            outcome={after}
            failed={p.failed}
            was={now}
            links={links}
            outOfDate={outOfDate}
            updating={updating}
          />
        </>
      ) : (
        <Side
          {...shared}
          caption={links ? "Select anything to change it" : "Now"}
          outcome={now}
          links={links}
        />
      )}
      <output className="crt-sr-only">{announced}</output>
    </section>
  );
}
