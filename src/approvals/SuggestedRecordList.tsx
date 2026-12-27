import { Button } from "@kb.ui/react";
import { useId, useState } from "react";
import { RecordChange } from "../outcome/RecordChange";
import type { SuggestedRecord, SuggestedRecords } from "./useSuggestedRecords";

/** More records than this start folded, so a long suggestion stays short. */
const SHOWN_AT_FIRST = 3;

export interface SuggestedRecordListProps {
  readonly suggestion: SuggestedRecords;
  readonly locked: boolean;
  /** True when `locked` only lasts until a save finishes. */
  readonly waiting: boolean;
  readonly saved: boolean;
  /** As in `RecordChangeProps`. */
  readonly outdated: boolean;
  readonly onOpenRecord?: (record: SuggestedRecord) => void;
}

/** Each record of a suggestion before and after. Several get their names above them. */
export function SuggestedRecordList(p: SuggestedRecordListProps) {
  const { suggestion, saved, onOpenRecord } = p;
  const { records, names, failed, updating, edited } = suggestion;
  const id = useId();
  const [showAll, setShowAll] = useState(false);
  const [everShown, setEverShown] = useState(false);
  const several = records.length > 1;
  const more = records.length - SHOWN_AT_FIRST;
  return (
    <>
      {/* Folding them again only hides them, so half-typed text isn't lost. */}
      {(everShown ? records : records.slice(0, SHOWN_AT_FIRST)).map((record, i) => {
        const { key, label, schema, preview, listed } = record;
        if (!schema) return null;
        return (
          <div
            key={key}
            className="crt-suggested-record"
            role={several ? "group" : undefined}
            aria-labelledby={several ? `${id}-${key}` : undefined}
            hidden={!showAll && i >= SHOWN_AT_FIRST}
          >
            {several && (
              <div className="crt-inspector-bar">
                <h5 id={`${id}-${key}`} className="crt-proposal-title crt-voice-names">
                  {label}
                </h5>
                {onOpenRecord && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    aria-label={`Open record ${label}`}
                    onClick={() => onOpenRecord(record)}
                  >
                    Open record
                  </Button>
                )}
              </div>
            )}
            <RecordChange
              schema={schema}
              preview={preview}
              failed={failed ?? (saved ? preview.error : null)}
              updating={updating}
              values={record.values}
              names={names}
              pictures={suggestion.pictures}
              errors={record.errors}
              source="agent"
              only={listed}
              locked={p.locked || listed.size === 0}
              waiting={p.waiting}
              saved={saved}
              outdated={p.outdated}
              onChange={(field, value) => suggestion.onChange(record, field, value)}
              onRawError={(field, error) => suggestion.onRawError(record, field, error)}
              onHalfTyped={(field) => suggestion.onHalfTyped(record, field)}
            />
            {record.readOnlyChanges.map(({ label, before, after }) => (
              <p key={label} className="crt-proposal-summary">
                {edited
                  ? `${label} stays ${before}. It can't be saved with your edits.`
                  : `Also ${saved ? "changed" : "changes"} ${label} from ${before} to ${after}.`}
              </p>
            ))}
          </div>
        );
      })}
      {more > 0 && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-expanded={showAll}
          onClick={() => {
            setShowAll(!showAll);
            setEverShown(true);
          }}
        >
          {showAll
            ? "Show fewer records"
            : `Show ${more} more ${more === 1 ? "record" : "records"}`}
        </Button>
      )}
    </>
  );
}
