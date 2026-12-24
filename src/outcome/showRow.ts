/** Space kept between a row and whatever covers the edge of its pane. */
const CLEARANCE = 8;

function paneOf(row: HTMLElement): HTMLElement | null {
  let pane = row.parentElement;
  while (pane) {
    const scrolls = /auto|scroll/.test(getComputedStyle(pane).overflowY);
    if (scrolls && pane.scrollHeight > pane.clientHeight) return pane;
    pane = pane.parentElement;
  }
  return null;
}

/** Scrolls only when the pane, the result or the footer cuts the row off, and only that far. */
export function showRow(row: HTMLElement) {
  const pane = paneOf(row);
  if (!pane) return;
  const result = row.closest(".crt-record-change")?.querySelector(".crt-result-block");
  const footer = row.closest("form")?.querySelector(".crt-inspector-foot");
  const edges = pane.getBoundingClientRect();
  const top = Math.max(edges.top, result?.getBoundingClientRect().bottom ?? edges.top);
  const bottom = Math.min(edges.bottom, footer?.getBoundingClientRect().top ?? edges.bottom);
  const { top: rowTop, bottom: rowBottom } = row.getBoundingClientRect();
  if (rowTop < top + CLEARANCE) pane.scrollTop += rowTop - top - CLEARANCE;
  else if (rowBottom > bottom - CLEARANCE) pane.scrollTop += rowBottom - bottom + CLEARANCE;
}
