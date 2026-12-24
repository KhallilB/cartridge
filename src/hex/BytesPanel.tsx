import { Button, Input, Table } from "@kb.ui/react";
import { type FormEvent, useState } from "react";
import type { StudioClient } from "../ipc/client";
import { SlimAlert } from "../ui/SlimAlert";
import { formatVersionLabel } from "../ui/versionLabel";
import { ReadFailure } from "./ReadFailure";
import {
  HEX_PAGE_BYTES,
  formatOffset,
  hexRows,
  parseOffset,
  parseRomRegion,
  rowStart,
} from "./hexModel";
import { useRuntimeRead } from "./useRuntimeRead";

export interface BytesPanelProps {
  readonly client: StudioClient;
  readonly projectId: string;
  readonly rev: number;
  readonly headRev: number;
  readonly onShowLatest: () => void;
  readonly romSize: number;
  readonly offset: number;
  readonly onOffsetChange: (offset: number) => void;
}

export function BytesPanel({
  client,
  projectId,
  rev,
  headRev,
  onShowLatest,
  romSize,
  offset,
  onOffsetChange,
}: BytesPanelProps) {
  const [draft, setDraft] = useState("");
  const [draftError, setDraftError] = useState<string | undefined>();
  const len = Math.min(HEX_PAGE_BYTES, romSize - offset);
  const {
    value: region,
    error,
    retry,
  } = useRuntimeRead(
    client,
    "rom_read_region",
    { project_id: projectId, rev, offset, len },
    parseRomRegion,
  );

  const goTo = (event: FormEvent) => {
    event.preventDefault();
    const target = parseOffset(draft);
    if (target === null) {
      setDraftError("Enter a hex offset, such as 1F0.");
    } else if (target >= romSize) {
      setDraftError(`This game ends at ${formatOffset(romSize - 1)}.`);
    } else {
      setDraftError(undefined);
      onOffsetChange(rowStart(target));
    }
  };

  return (
    <div className="hex-panel">
      <div className="hex-controls">
        <form className="hex-goto" onSubmit={goTo}>
          <Input
            label="Go to offset"
            size="sm"
            placeholder="0x1F0"
            value={draft}
            error={draftError}
            onChange={(e) => setDraft(e.target.value)}
          />
          <Button type="submit" variant="secondary" size="sm">
            Go
          </Button>
        </form>
        <div className="hex-pager">
          <Button
            variant="secondary"
            size="sm"
            disabled={offset === 0}
            onClick={() => onOffsetChange(Math.max(0, offset - HEX_PAGE_BYTES))}
          >
            Previous page
          </Button>
          <Button
            variant="secondary"
            size="sm"
            disabled={offset + HEX_PAGE_BYTES >= romSize}
            onClick={() => onOffsetChange(offset + HEX_PAGE_BYTES)}
          >
            Next page
          </Button>
        </div>
      </div>
      {rev !== headRev && (
        <SlimAlert
          tone="info"
          title={`Showing ${formatVersionLabel(rev)}.`}
          actions={
            <Button variant="secondary" size="sm" onClick={onShowLatest}>
              Show latest
            </Button>
          }
        >
          Your latest version is {formatVersionLabel(headRev)}.
        </SlimAlert>
      )}
      {error && <ReadFailure title="These bytes can't be read." message={error} onRetry={retry} />}
      {region && (
        <Table density="dense" className="hex-table crt-voice-counts">
          <Table.Caption>
            {`${formatVersionLabel(region.rev)}, ${region.bytes.length} bytes from ${formatOffset(region.offset)}. Read only.`}
          </Table.Caption>
          <Table.Head>
            <Table.Row>
              <Table.ColumnHeader>Offset</Table.ColumnHeader>
              <Table.ColumnHeader>Bytes</Table.ColumnHeader>
              <Table.ColumnHeader>Text</Table.ColumnHeader>
            </Table.Row>
          </Table.Head>
          <Table.Body>
            {hexRows(region.offset, region.bytes).map((row) => (
              <Table.Row key={row.offset}>
                <Table.RowHeader>{row.offset}</Table.RowHeader>
                <Table.Cell>{row.hex}</Table.Cell>
                <Table.Cell>{row.text}</Table.Cell>
              </Table.Row>
            ))}
          </Table.Body>
        </Table>
      )}
    </div>
  );
}
