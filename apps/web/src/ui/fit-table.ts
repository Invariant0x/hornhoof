/* A table stands as entries when its own columns need more than its frame. A card open below a row spans every column and
   wraps to their width: what it holds, or what spills out of it, does not decide the table's look, so it is left out of the
   measure and shows again at once, before anything is drawn. */
export function fitTable(table: HTMLTableElement): void {
  const frame = table.parentElement;
  if (!frame || !frame.clientWidth) return;
  const host = frame.clientWidth;
  const cards = [...table.querySelectorAll<HTMLElement>(':scope > tbody > tr.det')]
    .filter(card => card.style.display !== 'none');
  const previous = frame.style.minBlockSize;
  if (cards.length > 0) frame.style.minBlockSize = frame.offsetHeight + 'px';
  try {
    delete table.dataset.fit;
    for (const card of cards) card.style.display = 'none';
    const needs = table.scrollWidth;
    if (needs > host + 0.5) table.dataset.fit = 'entries';
  } finally {
    for (const card of cards) card.style.removeProperty('display');
    if (cards.length) frame.style.minBlockSize = previous;
  }
}
