import { Button, Dialog } from "@kb.ui/react";
import type { ReactNode } from "react";
import { evaluateProposal } from "../approvals/model";
import type { ProjectSnapshot, ProposalSummary } from "../ipc/types";
import { SchemePicker } from "../ui/schemePicker/SchemePicker";
import { DEFAULT_SCHEME_ID, type SchemeId } from "../ui/schemes";
import { formatVersionLabel } from "../ui/versionLabel";
import "./lookInside.css";

const LAYERS_SHOWN = 6;

export interface LookInsideProps {
  readonly open: boolean;
  readonly project: ProjectSnapshot;
  readonly proposals: readonly ProposalSummary[];
  readonly loadedRev: number | null;
  readonly onClose: () => void;
  readonly onSchemeChange: (scheme: SchemeId) => void;
  readonly onReviewSuggestions: () => void;
  readonly onReload?: () => void;
  readonly onCompareWith: (rev: number) => void;
  readonly onShowOriginal: () => void;
}

/** A map of the project, part by part. The running game carries on behind it. */
export function LookInside(props: LookInsideProps) {
  const { project, proposals, loadedRev, onReload, onCompareWith } = props;
  const { id, title, head_rev: head } = project.project;
  const waiting = proposals.filter((p) => evaluateProposal(p, head).eligible).length;
  const behind = loadedRev !== null && loadedRev < head;
  const layers = Array.from({ length: Math.min(LAYERS_SHOWN, head) }, (_, i) => head - i);
  const older = head - layers.length;

  const part = (name: string, content: ReactNode) => (
    <section className="crt-part" aria-label={name}>
      <h3 className="crt-voice-names">{name}</h3>
      <div>{content}</div>
    </section>
  );

  return (
    <Dialog open={props.open} onOpenChange={(next) => !next && props.onClose()}>
      <Dialog.Content
        title={title}
        description="The parts of this project. The original game is never changed."
        data-theme="dark"
        className="crt-look-inside crt-voice-reads"
      >
        <Dialog.Body>
          {part(
            "Project",
            <SchemePicker
              projectId={id}
              automatic={DEFAULT_SCHEME_ID}
              onSchemeChange={props.onSchemeChange}
            />,
          )}
          {waiting > 0 &&
            part(
              "Suggested",
              <Button variant="secondary" size="sm" onClick={props.onReviewSuggestions}>
                Review {waiting} {waiting === 1 ? "suggestion" : "suggestions"}
              </Button>,
            )}
          {part(
            "Loaded now",
            <div className="crt-part-row">
              <span className="crt-voice-counts">
                {loadedRev === null ? "Nothing is loaded" : formatVersionLabel(loadedRev)}
              </span>
              {onReload && (loadedRev === null || behind) && (
                <Button variant="primary" size="sm" onClick={onReload}>
                  Load {formatVersionLabel(head)}
                </Button>
              )}
            </div>,
          )}
          {part(
            "Versions",
            head === 0 ? (
              <p>Nothing has changed yet.</p>
            ) : (
              <ol className="crt-layers">
                {layers.map((rev) => (
                  <li key={rev}>
                    <Button
                      variant="ghost"
                      size="sm"
                      aria-label={`See what changed in ${formatVersionLabel(rev)}`}
                      onClick={() => onCompareWith(rev)}
                    >
                      {formatVersionLabel(rev)}
                      {rev === head && " · latest"}
                    </Button>
                  </li>
                ))}
                {older > 0 && <li className="wb-palette-meta">and {older} older</li>}
              </ol>
            ),
          )}
          {part(
            "Original game",
            <div className="crt-part-row">
              <span className="crt-voice-counts">
                {project.header.title} · {project.header.rom_size.toLocaleString("en-US")} bytes
              </span>
              <Button variant="ghost" size="sm" onClick={props.onShowOriginal}>
                View bytes
              </Button>
            </div>,
          )}
        </Dialog.Body>
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="ghost" />}>Close</Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}
