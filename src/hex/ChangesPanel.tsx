import { Button, Select, Table } from "@kb.ui/react";
import type { StudioClient } from "../ipc/client";
import { ReadFailure } from "./ReadFailure";
import { formatBytes, formatOffset, parseRomDiff } from "./hexModel";
import { useRuntimeRead } from "./useRuntimeRead";

const PAGE_HUNKS = 64;
const PREVIEW_BYTES = 8;

export interface Comparison {
  readonly fromRev: number;
  /** Null follows the latest revision, so a new commit shows up by itself. */
  readonly pinnedTo: number | null;
  /** Start offset of every page visited so far; the last one is on screen. */
  readonly pages: readonly number[];
  /** Revision those pages belong to; any other revision starts at page one. */
  readonly pagedTo: number;
}

export const FIRST_COMPARISON: Comparison = { fromRev: 0, pinnedTo: null, pages: [0], pagedTo: 0 };

export interface ChangesPanelProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly headRev: number;
  readonly comparison: Comparison;
  readonly onCompare: (comparison: Comparison) => void;
  readonly onShowBytes: (offset: number) => void;
}

const preview = (bytes: readonly number[]) =>
  bytes.length > PREVIEW_BYTES
    ? `${formatBytes(bytes.slice(0, PREVIEW_BYTES))} +${bytes.length - PREVIEW_BYTES} more`
    : formatBytes(bytes) || "none";

export function ChangesPanel({
  client,
  projectId,
  headRev,
  comparison,
  onCompare,
  onShowBytes,
}: ChangesPanelProps) {
  const { fromRev, pinnedTo } = comparison;
  const toRev = pinnedTo ?? headRev;

  if (headRev === 0) {
    return <p className="wb-empty">Nothing has changed yet. r0 is the original game.</p>;
  }

  const options = Array.from({ length: headRev + 1 }, (_, rev) => ({
    value: String(rev),
    label: rev === 0 ? "r0, original" : `r${rev}`,
  }));

  return (
    <div className="hex-panel">
      <div className="hex-pager">
        <Select
          label="From"
          options={options}
          value={String(fromRev)}
          onValueChange={(value) =>
            onCompare({ ...comparison, fromRev: Number(value), pages: [0] })
          }
        />
        <Select
          label="To"
          options={options}
          value={String(toRev)}
          onValueChange={(value) =>
            onCompare({
              ...comparison,
              pinnedTo: Number(value) === headRev ? null : Number(value),
              pages: [0],
            })
          }
        />
      </div>
      <ChangeList
        key={`${fromRev}:${toRev}`}
        client={client}
        projectId={projectId}
        fromRev={fromRev}
        toRev={toRev}
        pages={comparison.pagedTo === toRev ? comparison.pages : [0]}
        onPage={(pages) => onCompare({ ...comparison, pages, pagedTo: toRev })}
        onShowBytes={onShowBytes}
      />
    </div>
  );
}

interface ChangeListProps extends Pick<ChangesPanelProps, "client" | "projectId" | "onShowBytes"> {
  readonly fromRev: number;
  readonly toRev: number;
  readonly pages: readonly number[];
  readonly onPage: (pages: readonly number[]) => void;
}

function ChangeList({
  client,
  projectId,
  fromRev,
  toRev,
  pages,
  onPage,
  onShowBytes,
}: ChangeListProps) {
  const {
    value: diff,
    error,
    pending,
    retry,
  } = useRuntimeRead(
    client,
    "rom_diff",
    {
      project_id: projectId,
      from_rev: fromRev,
      to_rev: toRev,
      start_offset: pages.at(-1) ?? 0,
      max_hunks: PAGE_HUNKS,
    },
    parseRomDiff,
  );
  const next = diff?.nextOffset ?? null;
  // The cursor on screen is stale until its answer arrives: paging on it would skip or repeat.
  const page = (to: readonly number[]) => !pending && onPage(to);

  if (!diff && !error) return null;
  if (diff?.total === 0) {
    return <p className="wb-empty">{`r${fromRev} and r${toRev} are identical.`}</p>;
  }
  return (
    <>
      {error && (
        <ReadFailure title="These revisions can't be compared" message={error} onRetry={retry} />
      )}
      {diff && (
        <Table density="dense" className="hex-table crt-voice-counts">
          <Table.Caption>
            {`${diff.total} changed ${diff.total === 1 ? "range" : "ranges"} from r${fromRev} to r${toRev}`}
          </Table.Caption>
          <Table.Head>
            <Table.Row>
              <Table.ColumnHeader>Offset</Table.ColumnHeader>
              <Table.ColumnHeader>{`r${fromRev}`}</Table.ColumnHeader>
              <Table.ColumnHeader>{`r${toRev}`}</Table.ColumnHeader>
            </Table.Row>
          </Table.Head>
          <Table.Body>
            {diff.hunks.map((hunk) => (
              <Table.Row key={hunk.offset}>
                <Table.RowHeader>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={`Show ${formatOffset(hunk.offset)} in Bytes, latest revision`}
                    onClick={() => onShowBytes(hunk.offset)}
                  >
                    {formatOffset(hunk.offset)}
                  </Button>
                </Table.RowHeader>
                <Table.Cell>{preview(hunk.before)}</Table.Cell>
                <Table.Cell>{preview(hunk.after)}</Table.Cell>
              </Table.Row>
            ))}
          </Table.Body>
        </Table>
      )}
      <div className="hex-pager">
        <Button
          variant="secondary"
          size="sm"
          disabled={pages.length === 1}
          onClick={() => page(pages.slice(0, -1))}
        >
          Previous changes
        </Button>
        <Button
          variant="secondary"
          size="sm"
          disabled={next === null}
          onClick={() => next !== null && page([...pages, next])}
        >
          Next changes
        </Button>
      </div>
    </>
  );
}
