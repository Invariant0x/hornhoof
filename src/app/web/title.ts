// The title of the page names the ship the user chose; without a name it is only Hornhoof, never a stock name.
export const pageTitle = (name: string) => (name.trim() ? `${name.trim()} · Hornhoof` : "Hornhoof");

export function showTitle(page: { title: string }, name: string) {
  page.title = pageTitle(name);
}
