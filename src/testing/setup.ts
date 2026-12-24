export {};

if (typeof document !== "undefined") {
  // On a busy machine an answer can take longer than the usual second.
  const { configure } = await import("@testing-library/react");
  configure({ asyncUtilTimeout: 4000 });

  // jsdom looks up an unset inherited variable in time that doubles with each level of nesting,
  // and @kb.ui reads these two on every frame.
  document.documentElement.style.setProperty("--_kb-resin-core", "#000");
  document.documentElement.style.setProperty("--kb-surface-depth-motion", "1");
}
