export const DIALOG = "dialog, [role='dialog']";
export const inDialog = () => document.activeElement?.closest(DIALOG) != null;
