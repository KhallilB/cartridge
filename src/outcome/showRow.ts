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

/** Where the result ends, while it stays put over the rows that scroll by. */
function coveredTo(row: HTMLElement): number {
  const result = row.closest(".crt-record-change")?.querySelector(".crt-result-block");
  const stays = result && getComputedStyle(result).position === "sticky";
  return stays ? result.getBoundingClientRect().bottom : Number.NEGATIVE_INFINITY;
}

/** Scrolls only when the pane, the result or the footer cuts the row off, and only that far. */
export function showRow(row: HTMLElement) {
  const pane = paneOf(row);
  if (!pane) return;
  const foot = row.closest(".crt-proposal-card")?.querySelector(".crt-proposal-foot");
  // Where there is little height only its buttons stay, and it has no box itself.
  const isOpen = foot && getComputedStyle(foot).display === "contents";
  const footer =
    (isOpen ? foot.querySelector(".crt-proposal-actions") : foot) ??
    row.closest("form")?.querySelector(".crt-inspector-foot");
  const edges = pane.getBoundingClientRect();
  const top = Math.max(edges.top, coveredTo(row));
  const bottom = Math.min(edges.bottom, footer?.getBoundingClientRect().top ?? edges.bottom);
  const { top: rowTop, bottom: rowBottom } = row.getBoundingClientRect();
  if (rowTop < top + CLEARANCE) pane.scrollTop += rowTop - top - CLEARANCE;
  else if (rowBottom > bottom - CLEARANCE) pane.scrollTop += rowBottom - bottom + CLEARANCE;
}

/**
 * Like `scrollIntoView` to the nearest edge, but only in its own pane. WebKit also moves the
 * drawer around it, which hides the drawer's title.
 */
export function scrollPaneTo(record: HTMLElement) {
  const pane = paneOf(record);
  if (!pane) return;
  const edges = pane.getBoundingClientRect();
  const { top, bottom } = record.getBoundingClientRect();
  const toTop = top - edges.top;
  const toBottom = bottom - edges.bottom;
  // Opposite signs mean it already fits the pane, or fills it.
  if (toTop * toBottom > 0)
    pane.scrollTop += Math.abs(toTop) < Math.abs(toBottom) ? toTop : toBottom;
}
