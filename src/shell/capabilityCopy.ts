const descriptions: Readonly<Record<string, readonly [string, string]>> = {
  hex_inspect: ["bytes", "Read the game's bytes"],
  byte_diff: ["comparison", "See what changed between versions"],
  entity_read: ["records", "Browse records"],
  entity_edit: ["editing", "Edit records"],
  map_view: ["maps", "View maps"],
  patch_export: ["export", "Export patches"],
  playtest: ["emulator", "Play the game"],
};

export function capabilityCopy(kind: string) {
  const known = Object.hasOwn(descriptions, kind) ? descriptions[kind] : undefined;
  if (known) return known;
  return [kind.replace(/[_-]+/g, " ").trim() || "unknown feature", null] as const;
}
