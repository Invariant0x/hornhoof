// Read marks of the work chat (READ, F08). Only a dialog really on screen is read: the page is
// visible and the end of its feed is in view. It is read up to the last shown line of another that carries
// an id and its time (the letter's, as inbox gives them);
// your own letters, a greeting or a held answer never mark anything. The mark only moves forward and
// only for the dialog shown.

type Shown = Readonly<{ who: string; id?: string; at?: number }>;

export function mayMark(on: Readonly<{ pageVisible: boolean; endInView: boolean }>) {
  return on.pageVisible && on.endInView;
}

function lastId(lines: readonly Shown[]) {
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    const line = lines[i];
    if (line?.id && line.at && line.who !== "me") return { id: line.id, at: line.at, index: i };
  }
  return undefined;
}

export class ReadMarks {
  /** Per dialog, every agent reply id at or before the reported mark: none of them is sent again. */
  private readonly read = new Map<string, Set<string>>();

  /** `report` takes an agent for a direct dialog, a group's `group:<id>` for a group, and the time seen up to. */
  constructor(private readonly report: (of: string, at: number) => unknown) {}

  /** The dialog `key` is on screen with these lines. */
  shown(key: string, lines: readonly Shown[]) {
    const last = lastId(lines);
    const read = this.read.get(key) ?? new Set<string>();
    if (!last || read.has(last.id)) return;
    const told = lines.slice(0, last.index + 1).flatMap((line) => (line.id && line.who !== "me" && !read.has(line.id) ? [line.id] : []));
    for (const id of told) read.add(id);
    this.read.set(key, read);
    void Promise.resolve(this.report(key.startsWith("direct:") ? key.slice("direct:".length) : key, last.at)).then((marked) => {
      // A mark that was lost on the way is sent again when the lines are next on screen.
      if (marked === false) for (const id of told) read.delete(id);
    });
  }
}
