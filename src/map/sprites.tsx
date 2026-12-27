import { useLayoutEffect } from "react";
import { type PictureSource, type Pictures, usePictures } from "../outcome/usePictures";
import { type MapMark, markKey } from "./look";
import { paintPicture } from "./paint";

/** What everyone on a map looks like, as far as it has been read. */
export function createSprites() {
  const sets = new Map<string, Pictures>();
  /** What each one was last drawn as, by its key. */
  let shown = new Map<string, HTMLCanvasElement>();
  /** Every picture as it was last read, also once nobody has it any more. */
  const kept = new Map<string, HTMLCanvasElement>();
  const readOf = ({ picture }: MapMark) => picture && sets.get(picture.set)?.get(picture.id);
  /** The same picture as it was before, or else what they were last drawn as, while it is read. */
  const spriteOf = (mark: MapMark) => {
    if (!mark.picture) return undefined;
    const image = readOf(mark);
    if (image !== undefined) return image ? paintPicture(image) : undefined;
    return kept.get(`${mark.picture.set} ${mark.picture.id}`) ?? shown.get(markKey(mark));
  };
  return {
    /** Says whether they are others than before. */
    read(set: string, pictures: Pictures): boolean {
      const isNew = sets.get(set) !== pictures;
      sets.set(set, pictures);
      for (const [id, image] of pictures)
        if (image) kept.set(`${set} ${id}`, paintPicture(image));
        else kept.delete(`${set} ${id}`);
      return isNew;
    },
    /** What someone looks like who may not be drawn now, so it changes nothing about who is. */
    peek: spriteOf,
    /** Someone's old sprite stays until the new one is in. One that can't be read is left out. */
    of(marks: readonly MapMark[]): ReadonlyMap<MapMark, HTMLCanvasElement> {
      const found = marks.flatMap((mark) => {
        const sprite = spriteOf(mark);
        return sprite ? [[mark, sprite] as const] : [];
      });
      shown = new Map(found.map(([mark, sprite]) => [markKey(mark), sprite]));
      return new Map(found);
    },
    /** Whether a picture is still being read. One that can't be is not on its way. */
    waits: (mark: MapMark) => mark.picture !== undefined && readOf(mark) === undefined,
  };
}
export type Sprites = ReturnType<typeof createSprites>;

interface SpriteSetProps {
  readonly source: PictureSource;
  readonly set: string;
  readonly ids: readonly number[];
  readonly onRead: (set: string, pictures: Pictures) => void;
}

function SpriteSet({ source: { client, projectId, rev }, set, ids, onRead }: SpriteSetProps) {
  const pictures = usePictures(client, projectId, rev, set, ids);
  useLayoutEffect(() => onRead(set, pictures));
  return null;
}

/** Reads the pictures of everyone on a map. Each set has its own reader, as a hook can't loop. */
export function SpriteSets({
  marks,
  ...reader
}: Pick<SpriteSetProps, "source" | "onRead"> & { readonly marks: readonly MapMark[] }) {
  const sets = new Map<string, Set<number>>();
  for (const { picture } of marks)
    if (picture) sets.set(picture.set, (sets.get(picture.set) ?? new Set()).add(picture.id));
  // In order of their number, so that moving someone doesn't read them all again.
  return [...sets].map(([set, ids]) => (
    <SpriteSet key={set} {...reader} set={set} ids={[...ids].sort((a, b) => a - b)} />
  ));
}
