/** Draw nothing, besides spaces. `can_be_seen` in the runtime's `byte_suggestions.rs` has the same. */
const UNSEEN: readonly (readonly [number, number])[] = [
  [0xad, 0xad],
  [0x34f, 0x34f],
  [0x61c, 0x61c],
  [0x115f, 0x1160],
  [0x17b4, 0x17b5],
  [0x180b, 0x180f],
  [0x200b, 0x200f],
  [0x202a, 0x202e],
  [0x2060, 0x206f],
  [0x2800, 0x2800],
  [0x3164, 0x3164],
  [0xfe00, 0xfe0f],
  [0xfeff, 0xfeff],
  [0xffa0, 0xffa0],
  [0xfff0, 0xfffb],
  [0x1bca0, 0x1bca3],
  [0x1d173, 0x1d17a],
  [0xe0000, 0xe0fff],
];
const SPACE_OR_CONTROL = /[\p{White_Space}\p{Cc}]/u;

export const canBeSeen = (text: string): boolean =>
  [...text].some((char) => {
    const code = char.codePointAt(0) ?? 0;
    const isUnseen = UNSEEN.some(([from, to]) => code >= from && code <= to);
    return !isUnseen && !SPACE_OR_CONTROL.test(char);
  });
