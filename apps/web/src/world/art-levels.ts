/* Levels of a world picture (#2455): smaller copies the art intake build makes beside each picture the engine draws as a
   texture, in lossless WebP. The level 1/div is the picture at 1/div of its width and height; level 1 is the picture
   itself, only smaller on the wire. The engine draws a picture from the smallest level that still has a pixel for every
   pixel of the screen at the current zoom, so the far city downloads, decodes and keeps a sixteenth of the bytes. A
   level's file name holds the content hash of the picture it was made from, so a level of an older picture is never
   taken for the new one. Node and the browser both read this module: no engine code. */

export const ART_LEVEL_DIVS = [1, 2, 4] as const;
export type ArtLevelDiv = (typeof ART_LEVEL_DIVS)[number];

/* One level of a picture as art-index.json lists it, with the size, bytes and content hash of its own file. */
export type ArtLevel = Readonly<{ div: ArtLevelDiv; path: string; w: number; h: number; bytes: number; hash: string }>;

/* A picture's index entry as far as its levels go. */
type LevelledEntry = Readonly<{ w: number; h: number; bytes?: number; hash?: string; levels?: readonly ArtLevel[] }>;

/* `buildings/x/complete.png`, the picture's hash and 2 -> `buildings/x/complete.l2.<hash>.webp`. */
export function artLevelPath(path: string, div: ArtLevelDiv, sourceHash: string): string {
  return `${path.replace(/\.png$/i, '')}.l${div}.${sourceHash}.webp`;
}

/* The levels a picture of this size gets: 1/div only where div parts its width and height evenly, so every frame and
   anchor of the picture falls on whole pixels of the level, and only where the level keeps 32 pixels a side. */
export function levelDivsFor(w: number, h: number): ArtLevelDiv[] {
  return ART_LEVEL_DIVS.filter(div => w % div === 0 && h % div === 0 && (div === 1 || Math.min(w, h) / div >= 32));
}

/* Rounding of a scale made of zoom, device pixels and quality: no screen shows a millionth of a pixel. */
const SCALE_ROUNDING = 1e-6;

/* The coarsest level that still gives a pixel for every screen pixel at `scale` (screen pixels per picture pixel): a
   level is never drawn larger than its own pixels, so zooming in takes the finer level as soon as the zoom needs it
   (the head's condition for #2455: at 200 % and the largest zoom no level worse than the screen needs). */
export function divForScale(scale: number): ArtLevelDiv {
  return [...ART_LEVEL_DIVS].reverse().find(div => scale * div <= 1 + SCALE_ROUNDING) ?? 1;
}

/* The level of a picture at `div`, or null where the build made none. */
export function levelAt(entry: LevelledEntry | undefined, div: ArtLevelDiv): ArtLevel | null {
  return entry?.levels?.find(l => l.div === div) ?? null;
}

/* The file to read for a picture drawn at `div`, with the part it really is: the level there, else the nearest finer
   level the build made (a picture that 4 does not part evenly), else the picture itself. */
export function artFileAt(path: string, entry: LevelledEntry | undefined, div: ArtLevelDiv): Readonly<{ file: string; div: ArtLevelDiv }> {
  const finer = ART_LEVEL_DIVS.filter(d => d <= div).reverse();
  for (const d of finer) {
    const level = levelAt(entry, d);
    if (level) return { file: level.path, div: d };
  }
  return { file: path, div: 1 };
}

/* Every file a picture can be drawn from, finest first: level 1, the picture itself, then the coarser levels. */
export function artFilesOf(path: string, entry: LevelledEntry | undefined): Readonly<{ file: string; div: ArtLevelDiv }>[] {
  const levels = [...(entry?.levels ?? [])].sort((a, b) => a.div - b.div);
  const one = levels.filter(l => l.div === 1).map(l => ({ file: l.path, div: l.div }));
  return [...one, { file: path, div: 1 }, ...levels.filter(l => l.div !== 1).map(l => ({ file: l.path, div: l.div }))];
}

/* Every file an index lists, the pictures and their levels, with the bytes and hash each is kept by in the browser. */
export function indexedFiles(files: Readonly<Record<string, LevelledEntry>>): Map<string, Readonly<{ bytes?: number; hash?: string }>> {
  const out = new Map<string, Readonly<{ bytes?: number; hash?: string }>>();
  for (const [path, entry] of Object.entries(files)) {
    out.set(path, { bytes: entry.bytes, hash: entry.hash });
    for (const level of entry.levels ?? []) out.set(level.path, { bytes: level.bytes, hash: level.hash });
  }
  return out;
}
