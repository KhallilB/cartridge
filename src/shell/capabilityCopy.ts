import type { CapabilityDescriptor } from "../ipc/types";

const descriptions: Readonly<Record<string, readonly [string, string]>> = {
  hex_inspect: ["bytes", "Read the game's bytes"],
  byte_diff: ["comparison", "See what changed between versions"],
  entity_read: ["records", "Browse records"],
  entity_edit: ["editing", "Edit records"],
  entity_create: ["new records", "Create records"],
  entity_delete: ["deleting", "Delete records"],
  map_view: ["maps", "View maps"],
  patch_export: ["export", "Export patches"],
  playtest: ["emulator", "Play the game"],
};

export function capabilityCopy(kind: string) {
  const known = Object.hasOwn(descriptions, kind) ? descriptions[kind] : undefined;
  if (known) return known;
  return [kind.replace(/[_-]+/g, " ").trim() || "unknown feature", null] as const;
}

/** Why this game shows no records, then what a person can do anyway. */
export function whyNoRecords(capabilities: readonly CapabilityDescriptor[]): string {
  const reason = capabilities.find(({ kind }) => kind === "entity_read")?.reason;
  return `${reason ?? "This game has no records to show"}. You can still play it and look at its bytes. You can ask an agent for a change in your own words, once you connect one.`;
}
