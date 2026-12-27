import { Button } from "@kb.ui/react";
import { useEffect, useState } from "react";
import type { MapMark } from "../map/look";
import type { RecordRef } from "../outcome/model";
import { previewEdits } from "../outcome/usePreview";
import type { MapSource } from "./MapChip";
import { startersFor } from "./startersFor";

const MOST = 3;

export interface Starter {
  readonly label: string;
  readonly text: string;
}

export interface StartersProps {
  readonly starters: readonly Starter[];
  /** Out of reach, but they keep their room, so that the conversation doesn't jump. */
  readonly isHidden: boolean;
  readonly onChoose: (text: string) => void;
}

/** Ways to begin a message. Choosing one only writes it in the message box. */
export function Starters({ starters, isHidden, onChoose }: StartersProps) {
  if (starters.length === 0) return null;
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset is for the values of a form.
    <div
      role="group"
      aria-label="Ideas to start from"
      className="crt-chat-starters"
      style={{ visibility: isHidden ? "hidden" : undefined }}
    >
      {starters.map(({ label, text }) => (
        <Button
          key={label}
          variant="secondary"
          size="sm"
          // A browser leaves one alone that is partly in view.
          onFocus={(e) => e.currentTarget.scrollIntoView?.({ block: "nearest", inline: "nearest" })}
          onClick={() => onChoose(text)}
        >
          <span>{label}</span>
        </Button>
      ))}
    </div>
  );
}

interface PickStartersProps extends MapSource, Omit<StartersProps, "starters"> {
  readonly mark: MapMark;
}

/** Those for one person, who needs a `key`, out of what can be changed about them and the record behind them. */
export function PickStarters(props: PickStartersProps) {
  const { client, projectId, headRev, schemas, mark, isHidden, onChoose } = props;
  const { name } = mark;
  const isKnown = (ref: RecordRef | undefined): ref is RecordRef =>
    schemas.some(({ id }) => id === ref?.schema_id);
  // As text, because each new version brings the same ones in new objects.
  const refs = JSON.stringify([mark.record, mark.linked].filter(isKnown));
  const [labels, setLabels] = useState<readonly string[]>([]);
  useEffect(() => {
    let isWanted = true;
    const edits = (JSON.parse(refs) as RecordRef[]).map(({ schema_id, id }) => ({
      schemaId: schema_id,
      entityId: id,
      fields: {},
    }));
    if (edits.length === 0) return;
    const show = (labels: readonly string[]) =>
      isWanted && setLabels([...new Set(labels)].slice(0, MOST));
    // The same question as the editor has, so the game is read once for both.
    previewEdits(client, projectId, headRev, edits).then(
      (records) =>
        show(
          records.flatMap(({ schema_id, before }) => {
            const schema = schemas.find(({ id }) => id === schema_id);
            return schema ? startersFor(name, schema, before) : [];
          }),
        ),
      () => show([]),
    );
    return () => {
      isWanted = false;
    };
  }, [client, projectId, headRev, schemas, refs, name]);
  const starters = labels.map((label) => ({ label, text: label.replace(/…$/, " ") }));
  return <Starters starters={starters} isHidden={isHidden} onChoose={onChoose} />;
}
