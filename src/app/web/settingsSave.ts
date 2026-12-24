// Saving the settings sheet in the host. The ship name of a hosted project lives on the server: it is shown only
// after the server accepted it and never written to this browser; the star motion stays in this browser.
type Shown = { name: string; motion: boolean };

export async function saveSettings<S extends Shown>(
  next: S,
  {
    serverOwned,
    saveName,
    stored,
    store,
    apply,
  }: {
    /** A hosted project whose owner edits: the name is saved on the server. */
    serverOwned: boolean;
    saveName: (name: string) => Promise<boolean>;
    /** What this browser remembers now. */
    stored: () => S;
    store: (value: S) => boolean;
    apply: (value: S) => void;
  },
): Promise<boolean> {
  if (!serverOwned) {
    const kept = store(next);
    apply(next);
    return kept;
  }
  if (!(await saveName(next.name))) return false;
  apply(next);
  // Only the browser's own preference is written; the name this browser had stays as it was.
  store({ ...stored(), motion: next.motion });
  return true;
}

/** The ship name as shown: a project without a name yet is "unnamed" in the interface language, never a stock name. */
export const shownName = (name: string, unnamed: string) => name.trim() || unnamed;
