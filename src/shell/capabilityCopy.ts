import type { CapabilityKind } from "../ipc/types";

const descriptions: Record<CapabilityKind, readonly [string, string]> = {
  hex_inspect: ["bytes", "Read the game's bytes"],
  byte_diff: ["comparison", "See what changed between versions"],
  entity_read: ["records", "Browse records"],
  entity_edit: ["editing", "Edit records"],
  map_view: ["maps", "View maps"],
  patch_export: ["export", "Export patches"],
  playtest: ["emulator", "Play the game"],
};

export function capabilityCopy(kind: CapabilityKind) {
  if (Object.hasOwn(descriptions, kind)) return descriptions[kind];
  return [kind.replace(/[_-]+/g, " ").trim() || "unknown feature", null] as const;
}
