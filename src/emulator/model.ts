import type { ErrorPayload, ParseResult } from "../ipc/types";

export const GBA_WIDTH = 240;
export const GBA_HEIGHT = 160;
export const FRAME_RGBA_BYTES = GBA_WIDTH * GBA_HEIGHT * 4;

export type InputOwner = "human" | "agent";

export interface EmulatorStatus {
  readonly projectId: string;
  readonly rev: number;
  readonly artifactSha256: string;
  readonly frame: number;
  readonly paused: boolean;
  readonly speed: number;
  readonly inputOwner?: InputOwner;
}

export interface HeadBuild {
  readonly projectId: string;
  readonly rev: number;
  readonly sha256: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isCount = (v: unknown): v is number =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
const isText = (v: unknown): v is string => typeof v === "string" && v.length > 0;

/** A null value means the emulator answered but has no ROM loaded. */
export function parseEmulatorStatus(raw: unknown): ParseResult<EmulatorStatus | null> {
  if (!isRecord(raw)) return { ok: false, error: "invalid emulator status" };
  if (raw.project_id === null) return { ok: true, value: null };
  const { project_id, loaded_rev, loaded_artifact_sha256, frame, paused, speed, input_owner } = raw;
  if (
    !isText(project_id) ||
    !isCount(loaded_rev) ||
    !isText(loaded_artifact_sha256) ||
    !isCount(frame) ||
    typeof paused !== "boolean" ||
    !isCount(speed) ||
    speed === 0 ||
    (input_owner !== undefined && input_owner !== "human" && input_owner !== "agent")
  ) {
    return { ok: false, error: "invalid emulator status" };
  }
  const value: EmulatorStatus = {
    projectId: project_id,
    rev: loaded_rev,
    artifactSha256: loaded_artifact_sha256,
    frame,
    paused,
    speed,
    ...(input_owner === undefined ? {} : { inputOwner: input_owner }),
  };
  return { ok: true, value };
}

export interface EmulatorView {
  readonly status: EmulatorStatus;
  /** Known only from a capture; a change while paused means another client drew a new frame. */
  readonly frameSha: string | null;
}

export function parseFrameCapture(raw: unknown): ParseResult<EmulatorView | null> {
  if (!isRecord(raw) || !isText(raw.frame_sha256)) {
    return { ok: false, error: "invalid emulator frame capture" };
  }
  const status = parseEmulatorStatus(raw.status);
  if (!status.ok) return status;
  return { ok: true, value: status.value && { status: status.value, frameSha: raw.frame_sha256 } };
}

/** An undo can commit a newer revision with the same bytes; the running build is still current. */
export function isRunningHead(status: EmulatorStatus, head: HeadBuild): boolean {
  return (
    status.projectId === head.projectId &&
    (status.artifactSha256 === head.sha256 || status.rev > head.rev)
  );
}

// Bits match the GBA KEYINPUT order that emu_input documents.
const KEY_BITS: ReadonlyMap<string, number> = new Map([
  ["KeyX", 1 << 0],
  ["KeyZ", 1 << 1],
  ["Backspace", 1 << 2],
  ["Enter", 1 << 3],
  ["ArrowRight", 1 << 4],
  ["ArrowLeft", 1 << 5],
  ["ArrowUp", 1 << 6],
  ["ArrowDown", 1 << 7],
  ["KeyS", 1 << 8],
  ["KeyA", 1 << 9],
]);

export const KEY_HELP =
  "Arrows move. X is A, Z is B, Enter is Start, Backspace is Select, A is L, S is R.";

export function keyBit(code: string): number {
  return KEY_BITS.get(code) ?? 0;
}

export const OVERLAY_BUTTONS = [
  { label: "Up", bit: 1 << 6 },
  { label: "Down", bit: 1 << 7 },
  { label: "Left", bit: 1 << 5 },
  { label: "Right", bit: 1 << 4 },
  { label: "A", bit: 1 << 0 },
  { label: "B", bit: 1 << 1 },
  { label: "Start", bit: 1 << 3 },
] as const;

export interface EmuInputEvent {
  readonly keys: number;
  readonly source: string;
}

export interface EmuTakeoverEvent {
  readonly owner: InputOwner;
}

export function parseEmuInputEvent(payload: unknown): ParseResult<EmuInputEvent> {
  if (!isRecord(payload) || !isCount(payload.keys) || typeof payload.source !== "string") {
    return { ok: false, error: "invalid emu.input event" };
  }
  return { ok: true, value: { keys: payload.keys, source: payload.source } };
}

export function parseEmuTakeoverEvent(payload: unknown): ParseResult<EmuTakeoverEvent> {
  if (!isRecord(payload) || (payload.owner !== "human" && payload.owner !== "agent")) {
    return { ok: false, error: "invalid emu.takeover event" };
  }
  return { ok: true, value: { owner: payload.owner } };
}

export function describeStateError(error: ErrorPayload, slot: number): string {
  if (error.code === "STATE_INCOMPATIBLE") {
    return `Slot ${slot} was saved on a different build. Save states only work on the exact build they came from. The game is still running.`;
  }
  if (error.code === "NOT_FOUND") return `Slot ${slot} is empty. Save a state to it first.`;
  return error.message;
}
