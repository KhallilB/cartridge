import { type Ref, useState } from "react";
import { Swap } from "../ui/Swap";
import { FactList } from "./FactList";
import { Part, type PartLinks, Text } from "./Part";
import { Sprite } from "./Sprite";
import { type Fact, factInWords, isChanged, matchParts } from "./facts";
import {
  type Outcome,
  type OutcomePart,
  type OutcomePicture,
  type OutcomePiece,
  type OutcomePlace,
  partInWords,
} from "./model";
import { type PictureSource, usePictures } from "./usePictures";
import { useSettled } from "./useSettled";
import { useSplit } from "./useSplit";
import "./result.css";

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

function Piece({ piece, was, compared, links, titleClass, pictures }: PieceProps) {
  const { title, details, picture } = piece;
  const old = matchParts(was?.details ?? [], details);
  const differs = (now: OutcomePart, before?: OutcomePart) =>
    compared ? !before || partInWords(now) !== partInWords(before) : undefined;
  const renamed = differs(title, was?.title);
  return (
    <>
      <Part
        field={title.field}
        text={partInWords(title)}
        links={links}
        className={titleClass}
        changed={renamed}
      >
        {pictures && picture && (
          <span
            className="crt-result-small crt-result-plate"
            data-changed={(compared && isOther(picture, was?.picture)) || undefined}
          >
            <Picture picture={picture} source={pictures} scale={0.5} />
          </span>
        )}
        <Text changed={renamed}>{partInWords(title)}</Text>
      </Part>
      {details.map((detail, i) => {
        const text = partInWords(detail);
        const changed = differs(detail, old[i]);
        return (
          <Part
            // biome-ignore lint/suspicious/noArrayIndexKey: a detail is known only by its place.
            key={i}
            field={detail.field}
            text={text}
            links={links}
            className="crt-voice-counts"
            changed={changed}
          >
            <Text changed={changed}>{text}</Text>
          </Part>
        );
      })}
    </>
  );
}

const squaresOf = ({ x, y, x_field, y_field }: OutcomePlace) => [
  { field: x_field, at: x, text: `${x} across` },
  { field: y_field, at: y, text: `${y} down` },
];

interface PlaceProps {
  readonly place: OutcomePlace;
  /** Where it stood before the change. */
  readonly was?: OutcomePlace;
  readonly compared: boolean;
  readonly links?: PartLinks;
}

/** The map, and how far across and down it someone stands. */
function Place({ place, was, compared, links }: PlaceProps) {
  const before = was && squaresOf(was);
  const renamed = compared ? was?.map_name !== place.map_name : undefined;
  return (
    <div className="crt-result-place">
      <Part field={null} text={place.map_name} className="crt-result-map" changed={renamed}>
        <Text changed={renamed}>{place.map_name}</Text>
      </Part>
      <div>
        {squaresOf(place).map(({ field, at, text }, i) => {
          const changed = compared ? before?.[i]?.at !== at : undefined;
          return (
            <Part
              // biome-ignore lint/suspicious/noArrayIndexKey: across, then down.
              key={i}
              field={field}
              text={text}
              links={links}
              className="crt-voice-counts"
              changed={changed}
            >
              <Text changed={changed}>{text}</Text>
            </Part>
          );
        })}
      </div>
    </div>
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
  /** Why what it shows is old, to follow the caption. */
  readonly stale?: string | null;
  readonly updating?: boolean;
}

function Side(p: SideProps) {
  const { caption, pictures, outcome, failed, was, links, stale, updating } = p;
  return (
    <figure
      ref={p.element}
      className="crt-result-side"
      aria-label={caption}
      aria-busy={updating || undefined}
      data-out-of-date={!!stale || undefined}
    >
      <figcaption>
        <span>{caption}</span>
        {stale && (
          <>
            , <span>{stale}</span>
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
          {outcome.place && (
            <Place
              place={outcome.place}
              was={was?.place}
              compared={was !== undefined}
              links={links}
            />
          )}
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

const inWords = (outcome: Outcome, pictured: boolean, facts: readonly Fact[]) => {
  const { main, members, place } = outcome;
  const [first, ...rest] = [main, ...members].map(({ title, details }) =>
    [title, ...details].map(partInWords).join(" "),
  );
  return [
    first,
    ...(place ? [place.map_name, ...squaresOf(place).map(({ text }) => text)] : []),
    ...(pictured && main.picture ? [`${main.picture.label} picture`] : []),
    ...rest,
    ...facts
      .flatMap((fact) => [fact, ...(fact.more ?? [])])
      .filter(isChanged)
      .map(factInWords),
  ].join(", ");
};

export interface ResultProps {
  readonly now: Outcome;
  readonly after: Outcome | null;
  /** What is shown once for both sides, under them. */
  readonly facts: readonly Fact[];
  /** Why the change can't be shown, when previewing itself failed. */
  readonly failed: string | null;
  /** True once a change has an After, or a reason it can't be shown. */
  readonly split: boolean;
  /** True when Now is no longer what the game has. */
  readonly past: boolean;
  /** Where the outcome's pictures are read from. Without it there are none. */
  readonly pictures?: PictureSource;
  /** A suggestion isn't decided yet, so its frame is clear. */
  readonly state: "proposed" | "committed";
  readonly outOfDate: boolean;
  readonly updating: boolean;
  /** True once updating has taken long enough to say so. */
  readonly slow: boolean;
  /** Changes once the change it showed was saved and is what Now shows. */
  readonly savedAt?: number;
  /** Missing when nothing can be changed. */
  readonly links?: PartLinks;
}

/** What a record looks like in the game: one picture, or Now and After once something changes. */
export function Result(p: ResultProps) {
  const { now, after, facts, split, outOfDate, updating, links } = p;
  const shared = { split, pictures: p.pictures };
  const pictured = useIsPictured(p.pictures, after?.main.picture ?? null);
  const news =
    split && after && links && !outOfDate ? `After: ${inWords(after, pictured, facts)}` : "";
  const announced = useSettled(updating ? null : news);
  const sides = useSplit(split, p.savedAt);
  const stale = p.slow ? "updating…" : split && outOfDate ? "not updated" : null;
  return (
    <section
      className="crt-result"
      aria-label="Result"
      data-split={split || undefined}
      data-state={p.state}
    >
      {split && (
        <Side {...shared} element={sides.now} caption={p.past ? "Before" : "Now"} outcome={now} />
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
        caption={split ? "After" : links && !stale ? "Select anything to change it" : "Now"}
        outcome={split ? after : now}
        failed={split ? p.failed : null}
        was={split ? now : undefined}
        links={links}
        stale={stale}
        updating={updating}
      />
      {facts.length > 0 && (
        <FactList
          facts={facts}
          compared={split && after !== null}
          links={links}
          outOfDate={split && stale !== null}
        />
      )}
      <output className="crt-sr-only">{announced}</output>
    </section>
  );
}
