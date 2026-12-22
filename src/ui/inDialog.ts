export const inDialog = () => document.activeElement?.closest("dialog, [role='dialog']") != null;
