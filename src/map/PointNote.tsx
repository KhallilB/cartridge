import { Button } from "@kb.ui/react";
import { useState } from "react";
import { plainName } from "../chat/context";
import { ActionTooltip } from "../ui/ActionTooltip";
import { MOST_POINTS, type MapPoint, pointMark, spotInWords } from "./points";

const FULL = "Nine points is the most.";
const spotLabel = (point: MapPoint) =>
  point.name === null ? spotInWords(point) : plainName(point.name);

export interface PointNoteProps {
  readonly pointing: boolean;
  readonly points: readonly MapPoint[];
  /** True when all nine numbers are taken, including via typed numbers in the message box. */
  readonly isFull?: boolean;
  readonly onRemove: (...numbers: readonly number[]) => void;
  /** The way back to the message, where there is one. */
  readonly back?: { readonly label: string; readonly run: () => void } | undefined;
}

/** Says above the map what a click does, and has a button to take each point away. */
export function PointNote({ pointing, points, isFull = false, onRemove, back }: PointNoteProps) {
  if (!pointing && points.length === 0) return null;
  const atLimit = isFull || points.length >= MOST_POINTS;
  return (
    <div className="crt-map-points crt-arrive">
      {pointing && back && (
        <Button size="sm" variant="secondary" onClick={back.run}>
          {back.label}
        </Button>
      )}
      {points.length > 0 && (
        <Button size="sm" variant="secondary" onClick={() => onRemove(...points.map(({ n }) => n))}>
          Clear points
        </Button>
      )}
      {/* Read out by the status below the toolbar. */}
      {pointing && (atLimit || points.length === 0) && (
        <span aria-hidden="true">{atLimit ? FULL : "Click a person or a square"}</span>
      )}
      {points.map((point) => {
        const where = `${spotLabel(point)}, ${plainName(point.mapName)}`;
        return (
          <ActionTooltip key={point.n} label={`Remove ${where}`}>
            <Button
              size="sm"
              variant="ghost"
              aria-label={`Remove ${pointMark(point.n)} ${where}`}
              onClick={() => onRemove(point.n)}
            >
              {pointMark(point.n)} ×
            </Button>
          </ActionTooltip>
        );
      })}
    </div>
  );
}

export interface PointStatusProps extends Pick<PointNoteProps, "pointing" | "points" | "isFull"> {
  /** The number that was placed or changed last. */
  readonly last: number | null;
}

/** The same for screen readers. Only what changes is read again. */
export function PointStatus({ pointing, points, isFull = false, last }: PointStatusProps) {
  const [wasOn, setWasOn] = useState(false);
  if (pointing && !wasOn) setWasOn(true);
  const latest = points.find(({ n }) => n === last);
  const count = points.length;
  const atLimit = isFull || count >= MOST_POINTS;
  return (
    <output className="crt-sr-only" aria-atomic="false">
      <span>
        {pointing
          ? "Pointing is on. Choose someone or a square. Escape stops. "
          : wasOn && "Pointing is off. "}
      </span>
      <span>{latest && `Point ${latest.n} is ${spotLabel(latest)}. `}</span>
      <span>{count > 0 && `${count} of ${MOST_POINTS} points. `}</span>
      <span>{pointing && atLimit && FULL}</span>
    </output>
  );
}
