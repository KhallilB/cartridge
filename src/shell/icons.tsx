import type { ReactNode } from "react";

const PATHS = {
  entities: <path d="M2.5 4h11M2.5 8h11M2.5 12h7" />,
  map: <path d="m2 4 4-1.5 4 1.5 4-1.5V12l-4 1.5L6 12l-4 1.5zM6 2.5V12M10 4v9.5" />,
  bytes: <path d="M5.5 4 2 8l3.5 4M10.5 4 14 8l-3.5 4" />,
  changes: <path d="M5 2v7M2 5.5h6M9 12.5h5" />,
  checkpoints: <path d="M4 14V2.5h8L10 5.75 12 9H4" />,
  library: (
    <>
      <rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1" />
      <rect x="9" y="2.5" width="4.5" height="4.5" rx="1" />
      <rect x="2.5" y="9" width="4.5" height="4.5" rx="1" />
      <rect x="9" y="9" width="4.5" height="4.5" rx="1" />
    </>
  ),
  agent: <path d="M2.5 3h11v8H8l-3 2.5V11H2.5z" />,
  search: (
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="m10.5 10.5 3 3" />
    </>
  ),
  follow: (
    <>
      <circle cx="8" cy="8" r="5" />
      <circle cx="8" cy="8" r="1.5" fill="currentColor" />
    </>
  ),
  drawer: (
    <>
      <rect x="2" y="3" width="12" height="10" rx="1.5" />
      <path d="M6.5 3v10" />
    </>
  ),
  emulator: (
    <>
      <rect x="2" y="3" width="12" height="10" rx="1.5" />
      <path d="M9.5 3v10" />
    </>
  ),
  fill: <path d="M9.5 2.5h4v4M6.5 13.5h-4v-4M13.5 2.5 9 7M2.5 13.5 7 9" />,
  chevron: <path d="m4.5 6.5 3.5 3.5 3.5-3.5" />,
  close: <path d="m4 4 8 8M12 4l-8 8" />,
} as const satisfies Record<string, ReactNode>;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 16 }: { readonly name: IconName; readonly size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {PATHS[name]}
    </svg>
  );
}

/** The cartridge outline with its window cut out, as drawn below 32px. */
export function Mark() {
  return (
    <svg width="24" height="16" viewBox="0 0 192 124" aria-hidden="true" className="ws-mark">
      <path fillRule="evenodd" d="M40 0h112l40 7v97h-24v20H24v-20H0V7zM37.5 14h117v78h-117z" />
    </svg>
  );
}
