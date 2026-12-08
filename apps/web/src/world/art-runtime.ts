/* Runtime side of the art contract: reads a pack's art-index.json, decodes its pictures and sheets on first use from
   the pack's art files (art-files.ts: kept in the browser by content hash), and keeps sprites and placeholder graphics
   in one depth order. A pack without art, a folder without an index or a file that fails to load all leave the flat
   placeholders in place. */

import { BufferImageSource, Container, Graphics, ImageSource, MeshSimple, Rectangle, RenderLayer, Sprite, Texture } from 'pixi.js';
import { ART_CONTRACT_VERSION, validateArtIndex, type ArtIndex, type ArtIndexEntry, type ArtRect } from './art';
import { worldArtFiles, type WorldArtFiles } from './art-files';
import { ART_LEVEL_DIVS, artFileAt, artFilesOf, divForScale, type ArtLevelDiv } from './art-levels';
import { CLOTH_COLS, CLOTH_ROWS, clothIndices, clothUvs, clothVertexWeights, greyOf } from './cloth';
import type { WorldPackManifest } from './manifest';
import { maskedPremultiplied } from './tint-mask';

export type WorldArtStats = {
  indexedFiles: number;
  loadedTextures: number;
  buildingsDrawn: number;
  residentsDrawn: number;
  /* GPU bytes of the pictures held now, and the level they are drawn from (art-levels.ts, #2455). */
  textureBytes: number;
  levelDiv: number;
};

/* Drops files the contract check rejects, so one broken passport never breaks the whole city. */
function usableIndex(pack: WorldPackManifest, raw: ArtIndex): ArtIndex | null {
  if (raw.contract !== ART_CONTRACT_VERSION || raw.pack !== pack.id) return null;
  const report = validateArtIndex(pack, raw);
  if (report.errors.length === 0) return raw;
  const rejected = new Set(report.errors.map(e => e.slice(0, e.indexOf(':'))));
  const files: Record<string, ArtIndexEntry> = {};
  for (const [path, entry] of Object.entries(raw.files)) {
    if (!rejected.has(path)) files[path] = entry;
  }
  return { ...raw, files };
}

export type GreyPicture = Readonly<{ data: Uint8ClampedArray; w: number; h: number }>;
/* Reads a grey picture (a cloth mask) one byte per pixel; rejects when it cannot. */
export type GreyReader = (url: string) => Promise<GreyPicture>;
/* Reads a picture's RGBA pixels, straight alpha, four bytes per pixel; rejects when it cannot. */
export type PixelReader = (url: string) => Promise<GreyPicture>;

async function pixelsOfBlob(blob: Blob | null): Promise<GreyPicture> {
  if (!blob) throw new Error('no picture');
  const bitmap = await createImageBitmap(blob);
  /* A closed bitmap reads 0 by 0, so its size is taken first. */
  const { width: w, height: h } = bitmap;
  const ctx = new OffscreenCanvas(w, h).getContext('2d')!;
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  return { data: ctx.getImageData(0, 0, w, h).data, w, h };
}

async function greyOfBlob(blob: Blob | null): Promise<GreyPicture> {
  const { data, w, h } = await pixelsOfBlob(blob);
  return { data: greyOf(data), w, h };
}

/* The part of a picture its tint mask keeps (tint-mask.ts) as a texture, premultiplied, mipmaps for far zooms; read from
   a level 1/div, it measures the picture's own size. */
function maskedTextureOf(picture: GreyPicture, mask: GreyPicture, div: ArtLevelDiv): Texture {
  if (mask.w !== picture.w || mask.h !== picture.h) throw new Error('mask size');
  const resource = maskedPremultiplied(picture.data, mask.data);
  return new Texture({
    source: new BufferImageSource({
      resource,
      width: picture.w * div,
      height: picture.h * div,
      resolution: 1 / div,
      format: 'rgba8unorm',
      alphaMode: 'premultiplied-alpha',
      autoGenerateMipmaps: true,
    }),
  });
}

/* A picture as a texture the way the PixiJS loader makes one: alpha premultiplied on upload, mipmaps for far zooms. A
   level 1/div keeps the picture's own size (its resolution is 1/div), so frames, anchors and scales stay in the
   picture's pixels whichever level is drawn. */
async function textureOfBlob(blob: Blob | null, div: ArtLevelDiv): Promise<Texture> {
  if (!blob) throw new Error('no picture');
  const bitmap = await createImageBitmap(blob);
  return new Texture({ source: new ImageSource({ resource: bitmap, resolution: 1 / div, alphaMode: 'premultiply-alpha-on-upload', autoGenerateMipmaps: true }) });
}

/* GPU bytes of a texture with its mipmaps. */
const gpuBytes = (tex: Texture): number => Math.round(tex.source.pixelWidth * tex.source.pixelHeight * 4 * (4 / 3));

/* The GPU bytes the pictures may hold before those no frame has drawn lately are let go, by device class (#2455). */
export function artTextureBudget(device: Readonly<{ coarsePointer: boolean; shortSide: number; memoryGb?: number }>): number {
  const MB = 1024 * 1024;
  const small = device.coarsePointer || device.shortSide < 600 || (device.memoryGb !== undefined && device.memoryGb <= 4);
  return (small ? 160 : 384) * MB;
}

/* What the budget reads of a browser window: deviceMemory is Chromium's own. */
export type DeviceWindow = Readonly<{
  matchMedia?: (query: string) => { matches: boolean };
  screen: { width: number; height: number };
  navigator: { deviceMemory?: number };
}>;

/* The budget of this browser window; without one (Node), a desktop's. */
export function deviceTextureBudget(win: DeviceWindow | null = (globalThis.window as DeviceWindow | undefined) ?? null): number {
  if (!win) return artTextureBudget({ coarsePointer: false, shortSide: 1080 });
  return artTextureBudget({
    coarsePointer: win.matchMedia?.('(pointer: coarse)').matches === true,
    shortSide: Math.min(win.screen.width, win.screen.height),
    memoryGb: win.navigator.deviceMemory,
  });
}

/* A decoded texture with its GPU bytes and the last city pass that took it (see cityDrawn). */
type Held = { tex: Texture; bytes: number; usedAt: number };
type Slot = Held | 'loading' | 'failed';
const held = (slot: Slot | undefined): Held | null => (slot && typeof slot === 'object' ? slot : null);

export class WorldArtLibrary {
  readonly index: ArtIndex | null;
  readonly stats: WorldArtStats;
  private readonly baseUrl: string;
  /* By the file read: a picture, or one of its levels. */
  private readonly textures = new Map<string, Slot>();
  /* By picture and mask file. */
  private readonly masked = new Map<string, Slot>();
  /* Cut frames by their source and rectangle. */
  private readonly frames = new Map<string, Texture>();
  private readonly framesOf = new Map<number, string[]>();
  private readonly cloths = new Map<string, Float32Array | 'loading' | 'failed'>();
  private readonly listeners = new Set<() => void>();
  private destroyed = false;
  /* The level drawn now (art-levels.ts); null until the engine tells a scale, which draws the pictures themselves. */
  private div: ArtLevelDiv | null = null;
  /* City passes so far: a texture no pass took since the one before last is on no sprite. */
  private cityPasses = 0;
  private readonly budget: number;

  private readonly grey: GreyReader;
  private readonly pixels: PixelReader;
  private readonly files: WorldArtFiles | null;

  private constructor(baseUrl: string, index: ArtIndex | null, files: WorldArtFiles | null, grey?: GreyReader, pixels?: PixelReader, budget?: number) {
    this.baseUrl = baseUrl;
    this.index = index;
    this.files = files;
    this.budget = budget ?? deviceTextureBudget();
    const blob = (url: string) => (files ? files.blob(url.slice(baseUrl.length)) : Promise.resolve(null));
    this.grey = grey ?? (url => blob(url).then(greyOfBlob));
    this.pixels = pixels ?? (url => blob(url).then(pixelsOfBlob));
    this.stats = {
      indexedFiles: index ? Object.keys(index.files).length : 0,
      loadedTextures: 0,
      buildingsDrawn: 0,
      residentsDrawn: 0,
      textureBytes: 0,
      levelDiv: 1,
    };
  }

  static none(): WorldArtLibrary {
    return new WorldArtLibrary('', null, null);
  }

  /* The pack's index from its art files (one read per page), with the files the contract rejects left out. */
  static async load(
    pack: WorldPackManifest,
    files: WorldArtFiles | null = worldArtFiles(pack),
    grey?: GreyReader,
    pixels?: PixelReader,
    budget?: number,
  ): Promise<WorldArtLibrary> {
    const baseUrl = pack.art?.baseUrl;
    if (!baseUrl || !files) return WorldArtLibrary.none();
    const raw = await files.index();
    const index = raw ? usableIndex(pack, raw) : null;
    return index ? new WorldArtLibrary(baseUrl, index, files, grey, pixels, budget) : WorldArtLibrary.none();
  }

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed(): void {
    for (const l of this.listeners) l();
  }

  /* Screen pixels per picture pixel as the engine draws now (zoom, device pixels, frame quality): picks the level the
     pictures are drawn from, and redraws when it changes. */
  setScale(scale: number): void {
    const next = divForScale(scale, this.div ?? undefined);
    if (next === this.div) return;
    const first = this.div === null;
    this.div = next;
    this.stats.levelDiv = next;
    if (!first) this.changed();
  }

  /* The engine drew the city again: every texture on a city sprite was taken in this pass. Lets go of the textures no
     pass took since the one before, least lately taken first, while the pictures hold more than the budget. */
  cityDrawn(): void {
    this.cityPasses++;
    if (this.stats.textureBytes <= this.budget) return;
    const idle = [...this.textures, ...this.masked]
      .map(([key, slot]) => [key, held(slot)] as const)
      .filter((e): e is readonly [string, Held] => e[1] !== null && e[1].usedAt < this.cityPasses - 1)
      .sort((a, b) => a[1].usedAt - b[1].usedAt);
    for (const [key, h] of idle) {
      if (this.stats.textureBytes <= this.budget) break;
      this.let(key, h);
    }
  }

  private let(key: string, h: Held): void {
    if (!this.textures.delete(key)) this.masked.delete(key);
    for (const frame of this.framesOf.get(h.tex.source.uid) ?? []) {
      this.frames.get(frame)?.destroy(false);
      this.frames.delete(frame);
    }
    this.framesOf.delete(h.tex.source.uid);
    this.stats.textureBytes -= h.bytes;
    h.tex.destroy(true);
  }

  private take(h: Held): Texture {
    h.usedAt = this.cityPasses;
    return h.tex;
  }

  private keep(map: Map<string, Slot>, key: string, tex: Texture): void {
    if (this.destroyed) {
      tex.destroy(true);
      return;
    }
    const bytes = gpuBytes(tex);
    map.set(key, { tex, bytes, usedAt: this.cityPasses });
    this.stats.loadedTextures++;
    this.stats.textureBytes += bytes;
    this.changed();
  }

  /* The whole picture as a texture at the level drawn now, or null while it loads or after it failed; while its level
     loads, the picture from another level already decoded, so a zoom never leaves a hole. */
  texture(path: string): Texture | null {
    const entry = this.index?.files[path];
    if (!entry) return null;
    const at = this.fileToRead(path, entry);
    const ready = held(this.textures.get(at.file));
    if (ready) return this.take(ready);
    if (!this.textures.has(at.file)) this.loadTexture(at.file, at.div);
    return this.standIn(path, entry);
  }

  /* The file of a picture at the level drawn now; a level that failed gives way to the picture itself. */
  private fileToRead(path: string, entry: ArtIndexEntry): Readonly<{ file: string; div: ArtLevelDiv }> {
    const at = artFileAt(path, entry, this.div ?? 1);
    return this.textures.get(at.file) === 'failed' && at.file !== path ? { file: path, div: 1 } : at;
  }

  /* The picture from any level already decoded, finest first, or null. */
  private standIn(path: string, entry: ArtIndexEntry): Texture | null {
    for (const other of artFilesOf(path, entry)) {
      const h = held(this.textures.get(other.file));
      if (h) return this.take(h);
    }
    return null;
  }

  private loadTexture(file: string, div: ArtLevelDiv): void {
    this.textures.set(file, 'loading');
    (this.files ? this.files.blob(file) : Promise.resolve(null))
      .then(blob => textureOfBlob(blob, div))
      .then(
        tex => this.keep(this.textures, file, tex),
        () => {
          if (!this.destroyed) this.textures.set(file, 'failed');
        },
      );
  }

  /* The cloth mesh's vertex weights from a cloth mask (cloth.ts), or null while it loads or after it failed. The weights
     are the same at every level, so the mask is read at the level drawn when it is first asked for. */
  clothWeights(path: string): Float32Array | null {
    const entry = this.index?.files[path];
    if (!entry) return null;
    const known = this.cloths.get(path);
    if (known instanceof Float32Array) return known;
    if (known) return null;
    this.cloths.set(path, 'loading');
    this.grey(`${this.baseUrl}${artFileAt(path, entry, this.div ?? 1).file}`).then(
      grey => {
        if (this.destroyed) return;
        this.cloths.set(path, clothVertexWeights(grey.data, grey.w, grey.h, CLOTH_COLS, CLOTH_ROWS));
        this.changed();
      },
      () => this.cloths.set(path, 'failed'),
    );
    return null;
  }

  /* The picture and mask files of a masked picture at a level: both at the same level, else both at full size. */
  private maskedFiles(path: string, mask: string, div: ArtLevelDiv): Readonly<{ key: string; picture: string; mask: string; div: ArtLevelDiv }> {
    const files = this.index!.files;
    let p = artFileAt(path, files[path], div);
    let m = artFileAt(mask, files[mask], div);
    if (p.div !== m.div) {
      p = artFileAt(path, files[path], 1);
      m = artFileAt(mask, files[mask], 1);
    }
    return { key: `${p.file}|${m.file}`, picture: p.file, mask: m.file, div: p.div };
  }

  /* The part of a picture its tint mask keeps (a flag's cloth, tint-mask.ts), or null while either loads or after one
     failed or the two differ in size; while its level loads, the one of another level already made. */
  maskedTexture(path: string, mask: string): Texture | null {
    if (!this.index?.files[path] || !this.index.files[mask]) return null;
    const at = this.maskedFiles(path, mask, this.div ?? 1);
    const known = this.masked.get(at.key);
    const ready = held(known);
    if (ready) return this.take(ready);
    if (!known) this.loadMasked(at);
    for (const div of ART_LEVEL_DIVS) {
      const h = held(this.masked.get(this.maskedFiles(path, mask, div).key));
      if (h) return this.take(h);
    }
    return null;
  }

  private loadMasked(at: Readonly<{ key: string; picture: string; mask: string; div: ArtLevelDiv }>): void {
    this.masked.set(at.key, 'loading');
    Promise.all([this.pixels(`${this.baseUrl}${at.picture}`), this.grey(`${this.baseUrl}${at.mask}`)])
      .then(([picture, grey]) => maskedTextureOf(picture, grey, at.div))
      .then(
        tex => this.keep(this.masked, at.key, tex),
        () => {
          if (!this.destroyed) this.masked.set(at.key, 'failed');
        },
      );
  }

  /* A whole picture, or with a tint mask the part of it the mask keeps; null while loading or after a failure. */
  pictureTexture(path: string, mask?: string): Texture | null {
    return mask ? this.maskedTexture(path, mask) : this.texture(path);
  }

  /* One frame of a sheet or a cut of a picture, cached per rectangle of the texture it is cut from; with a tint mask, of
     the part the mask keeps. The rectangle is in the picture's pixels at every level. */
  frame(path: string, rect: ArtRect, mask?: string): Texture | null {
    const base = this.pictureTexture(path, mask);
    if (!base) return null;
    const source = base.source;
    const key = `${source.uid}#${rect.x},${rect.y},${rect.w},${rect.h}`;
    let tex = this.frames.get(key);
    if (!tex) {
      const w = Math.min(rect.w, source.width - rect.x);
      const h = Math.min(rect.h, source.height - rect.y);
      if (w <= 0 || h <= 0) return null;
      tex = new Texture({ source, frame: new Rectangle(rect.x, rect.y, w, h) });
      this.frames.set(key, tex);
      const cut = this.framesOf.get(source.uid);
      if (cut) cut.push(key);
      else this.framesOf.set(source.uid, [key]);
    }
    return tex;
  }

  destroy(): void {
    this.destroyed = true;
    this.listeners.clear();
    for (const tex of this.frames.values()) tex.destroy(false);
    this.frames.clear();
    this.framesOf.clear();
    for (const slot of [...this.textures.values(), ...this.masked.values()]) held(slot)?.tex.destroy(true);
    this.textures.clear();
    this.masked.clear();
  }
}

/* Keeps placeholder graphics and art sprites interleaved in painter's order inside one container:
   consecutive placeholders share one Graphics, each sprite sits between them where it belongs.
   With a depth layer, every object also renders through that layer at the current `depth` (world y of its ground
   point), so the plants and people of other pools sort in between; placeholders share a Graphics only at one depth. */
export class DisplayRunPool {
  readonly container: Container;
  private readonly freeGraphics: Graphics[] = [];
  private readonly freeSprites: Sprite[] = [];
  private readonly freeCloths: MeshSimple[] = [];
  private readonly depthLayer: RenderLayer | null;
  /* Depth of the objects handed out next. */
  depth = 0;

  constructor(container: Container, depthLayer: RenderLayer | null = null) {
    this.container = container;
    this.depthLayer = depthLayer;
  }

  private place(child: Graphics | Sprite | MeshSimple): void {
    this.container.addChild(child);
    if (this.depthLayer) {
      child.zIndex = this.depth;
      this.depthLayer.attach(child);
    }
  }

  begin(): void {
    for (const child of this.container.removeChildren()) {
      if (child instanceof Sprite) this.freeSprites.push(child);
      else if (child instanceof Graphics) this.freeGraphics.push(child);
      else if (child instanceof MeshSimple) this.freeCloths.push(child);
    }
  }

  graphics(): Graphics {
    const last = this.container.children[this.container.children.length - 1];
    if (last instanceof Graphics && (!this.depthLayer || last.zIndex === this.depth)) return last;
    const g = this.freeGraphics.pop() ?? new Graphics();
    g.clear();
    this.place(g);
    return g;
  }

  sprite(texture: Texture): Sprite {
    const s = this.freeSprites.pop() ?? new Sprite();
    s.texture = texture;
    s.tint = 0xffffff;
    s.alpha = 1;
    s.rotation = 0;
    s.skew.set(0, 0);
    s.blendMode = 'normal';
    s.visible = true;
    this.place(s);
    return s;
  }

  /* A cloth mesh over the whole of `texture` (cloth.ts); its vertices are set by the wind pass. */
  cloth(texture: Texture): MeshSimple {
    const mesh =
      this.freeCloths.pop() ??
      new MeshSimple({ texture, vertices: new Float32Array(CLOTH_COLS * CLOTH_ROWS * 2), uvs: clothUvs(), indices: clothIndices() });
    mesh.texture = texture;
    mesh.tint = 0xffffff;
    mesh.visible = true;
    this.place(mesh);
    return mesh;
  }

  clear(): void {
    this.begin();
  }

  destroy(): void {
    this.begin();
    for (const g of this.freeGraphics) g.destroy();
    for (const s of this.freeSprites) s.destroy();
    for (const m of this.freeCloths) m.destroy();
    this.freeGraphics.length = 0;
    this.freeSprites.length = 0;
    this.freeCloths.length = 0;
  }
}

export function parseArtTint(color: string | undefined): number {
  const m = color ? /^#([0-9a-f]{6})$/i.exec(color.trim()) : null;
  return m ? Number.parseInt(m[1]!, 16) : 0xffffff;
}
