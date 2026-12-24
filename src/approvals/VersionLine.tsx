import type { VersionName } from "../ipc/types";
import { formatVersionLabel } from "../ui/versionLabel";
import type { VersionNames } from "./useVersionNames";
import "./timeline.css";
import "./whatChanges.css";

/** The words the suggestion card uses for a sentence Cartridge can't check. */
const SAYS = "The agent says: ";

const inWords = ({ name, byAgent }: VersionName) => (byAgent ? `${SAYS}${name}` : name);

/** On one line: what changed, then the number. The original game has no number to add. */
export function versionOption(rev: number, names: VersionNames): string {
  const version = names.get(rev);
  if (!version) return formatVersionLabel(rev);
  return rev === 0 ? version.name : `${inWords(version)} · ${formatVersionLabel(rev)}`;
}

export interface VersionLineProps {
  readonly rev: number;
  readonly names: VersionNames;
  readonly isCurrent?: boolean;
}

/** What changed in a version, then its number. Cut only on screen, so it is always read in full. */
export function VersionLine({ rev, names, isCurrent = false }: VersionLineProps) {
  const version = names.get(rev);
  const number = version && rev === 0 ? "" : formatVersionLabel(rev);
  const count = [number, isCurrent ? "current" : ""].filter(Boolean).join(" · ");
  return (
    <span className="crt-version">
      {version && (
        <span className="crt-version-name">
          {version.byAgent && <span className="crt-agent-words">{SAYS}</span>}
          <bdi>{version.name}</bdi>
        </span>
      )}{" "}
      {count && <span className="crt-version-number crt-voice-counts">{count}</span>}
    </span>
  );
}
