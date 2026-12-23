import { type ReactNode, type Ref, useState } from "react";
import { Swap } from "../ui/Swap";
import { Sprite } from "./Sprite";
import type { Outcome, OutcomePicture, OutcomePiece } from "./model";
import type { Highlight } from "./useHighlight";
import { type PictureSource, usePictures } from "./usePictures";
import { useSettled } from "./useSettled";
import { useSplit } from "./useSplit";
import "./result.css";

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
  /** Whether it differs from before the change, or undefined when nothing is compared. */
  readonly changed?: boolean;
  readonly children: ReactNode;
}

function Part({ field, text, links, className, changed, children }: PartProps) {
  const shared = {
    className: `crt-result-part crt-press ${className}`,
    "data-same": changed === false || undefined,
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

const nameOf = ({ set, id }: OutcomePicture) => `${set}:${id}`;

interface PictureProps {
  readonly picture: OutcomePicture;
  readonly source: PictureSource;
  readonly scale: 0.5 | 2;
  readonly label?: string;
}

/** A picture on its grey square. The last one stays until the next has been read. */
function Picture({ picture, source, scale, label }: PictureProps) {
  const image = usePicture(source, picture);
  const [read, setRead] = useState({ image, name: nameOf(picture) });
  if (image && image !== read.image) setRead({ image, name: nameOf(picture) });
  if (image === null) return null;
  return (
    <Swap value={read.name} className="crt-result-square">
      <Sprite image={image ?? read.image ?? undefined} scale={scale} label={label} />
    </Swap>
  );
}

const isOther = (picture: OutcomePicture, was: OutcomePicture | null | undefined) =>
  !was || nameOf(was) !== nameOf(picture);

interface PortraitProps {
  readonly picture: OutcomePicture;
  readonly changed?: boolean;
  /** Which side it is on, once there are two. */
  readonly caption: string | null;
  readonly source: PictureSource;
  readonly links?: PartLinks;
}

/** The large picture. A change shows on its frame, never on the art. */
function Portrait({ picture, changed, caption, source, links }: PortraitProps) {
  if (usePicture(source, picture) === null) return null;
  const label = caption ? `${caption}: ${picture.label}` : picture.label;
  return (
    <Part
      field={picture.field}
      text={label}
      links={links}
      className="crt-result-picture crt-result-plate"
      changed={changed}
    >
      <Picture picture={picture} source={source} scale={2} label={label} />
    </Part>
  );
}

interface PieceProps {
  readonly piece: OutcomePiece;
  /** The same piece before the change. Missing when it was not there. */
  readonly was?: OutcomePiece;
  readonly compared: boolean;
  readonly links?: PartLinks;
  readonly titleClass: string;
  /** Where its small picture is read from. It goes inside the title, as both open one value. */
  readonly pictures?: PictureSource;
}

interface TextProps {
  readonly children: string;
  readonly changed?: boolean;
}

/** Its plate shows once it differs. */
const Text = ({ children, changed }: TextProps) => (
  <Swap
    value={children}
    className="crt-result-text crt-result-plate"
    data-changed={changed || undefined}
  >
    {children}
  </Swap>
);

function Piece({ piece, was, compared, links, titleClass, pictures }: PieceProps) {
  const { title, details, picture } = piece;
  const differs = (now: string, before?: string) => (compared ? now !== before : undefined);
  const renamed = differs(title.text, was?.title.text);
  return (
    <>
      <Part {...title} links={links} className={titleClass} changed={renamed}>
        {pictures && picture && (
          <span
            className="crt-result-small crt-result-plate"
            data-changed={(compared && isOther(picture, was?.picture)) || undefined}
          >
            <Picture picture={picture} source={pictures} scale={0.5} />
          </span>
        )}
        <Text changed={renamed}>{title.text}</Text>
      </Part>
      {details.map((detail, i) => {
        const changed = differs(detail.text, was?.details[i]?.text);
        return (
          <Part
            // biome-ignore lint/suspicious/noArrayIndexKey: a detail is known only by its place.
            key={i}
            {...detail}
            links={links}
            className="crt-voice-counts"
            changed={changed}
          >
            <Text changed={changed}>{detail.text}</Text>
          </Part>
        );
      })}
    </>
  );
}

interface SideProps {
  readonly element: Ref<HTMLElement>;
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
      ref={p.element}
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
            <div className="crt-result-portrait">
              <Portrait
                picture={outcome.main.picture}
                changed={was && isOther(outcome.main.picture, was.main.picture)}
                caption={p.split ? caption : null}
                source={pictures}
                links={links}
              />
            </div>
          )}
          <div
            className="crt-result-main"
            data-scrolls={
              (was && outcome.main.details.length > was.main.details.length) || undefined
            }
          >
            <Piece
              piece={outcome.main}
              was={was?.main}
              compared={was !== undefined}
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
                compared={was !== undefined}
                links={links}
                titleClass=""
                pictures={pictures}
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
  /** Changes once the change it showed was saved and is what Now shows. */
  readonly savedAt?: number;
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
  const sides = useSplit(split, p.savedAt);
  return (
    <section
      className="crt-result"
      aria-label="Result"
      data-split={split || undefined}
      data-state={p.state}
    >
      {split && (
        <Side {...shared} element={sides.now} caption={p.saved ? "Before" : "Now"} outcome={now} />
      )}
      {split && (
        <span className="crt-result-arrow" aria-hidden="true">
          →
        </span>
      )}
      {/* One element whether it is After or on its own, so focus in it is never lost. */}
      <Side
        {...shared}
        element={sides.live}
        caption={split ? "After" : links ? "Select anything to change it" : "Now"}
        outcome={split ? after : now}
        failed={split ? p.failed : null}
        was={split ? now : undefined}
        links={links}
        outOfDate={split && outOfDate}
        updating={split && updating}
      />
      <output className="crt-sr-only">{announced}</output>
    </section>
  );
}
