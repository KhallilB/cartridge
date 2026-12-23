// jsdom looks up an unset inherited variable in time that doubles with each level of nesting,
// and @kb.ui reads these two on every frame.
if (typeof document !== "undefined") {
  document.documentElement.style.setProperty("--_kb-resin-core", "#000");
  document.documentElement.style.setProperty("--kb-surface-depth-motion", "1");
}
