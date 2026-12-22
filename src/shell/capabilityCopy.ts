import type { CapabilityKind } from "../ipc/types";

const descriptions: Record<CapabilityKind, readonly [string, string]> = {
  hex_inspect: ["Hex", "Inspect ROM bytes"],
  byte_diff: ["Diff", "Compare byte changes"],
  entity_read: ["Entities", "Browse entities"],
  entity_edit: ["Editing", "Edit entity fields"],
  map_view: ["Maps", "View maps"],
  patch_export: ["Patches", "Export patches"],
  playtest: ["Emulator", "Playtest the project"],
};

export function capabilityCopy(kind: CapabilityKind) {
  if (Object.hasOwn(descriptions, kind)) return descriptions[kind];
  const name = kind.replace(/[_-]+/g, " ").trim();
  return [name.charAt(0).toUpperCase() + name.slice(1) || "Unknown capability", null] as const;
}
