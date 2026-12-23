/** Plain workflow label for a project revision (0 = Original, N = vN). */
export function formatVersionLabel(rev: number): string {
  return rev === 0 ? "Original" : `v${rev}`;
}

/** The same, to go inside a sentence. */
export const versionInWords = (rev: number): string =>
  rev === 0 ? "the original game" : formatVersionLabel(rev);
