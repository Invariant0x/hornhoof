// Only the marks already chosen by the crew directory and our own reach this adapter.
// Each viewer gets local pixels. The world never sees an account, a provider URL or a key.
import type { Pilot } from "./orbit";
import hornhoof from "./hornhoof.png?url";

type Mark = { people: string[]; rgba: Uint8Array; chest?: true };
/** Points of a side. The square is 23 cm on the grey shirt: 11 points to a centimetre, twice what the cloth has. */
const SIDE = 256;

function bundled(source: string) {
  if (/^data:image\/(?:svg\+xml|png|webp)[,;]/i.test(source)) return true;
  try {
    const url = new URL(source, location.href);
    return url.origin === location.origin && /^https?:$/.test(url.protocol) && /\.(svg|png|webp)$/i.test(url.pathname);
  } catch {
    return false;
  }
}

async function patch(source: string) {
  const image = new Image();
  image.src = source;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = SIDE;
  const c = canvas.getContext("2d");
  if (!c) throw new Error("No canvas for the uniform");
  const scale = (SIDE * .72) / Math.max(1, image.naturalWidth, image.naturalHeight);
  const w = scale * image.naturalWidth, h = scale * image.naturalHeight;
  c.drawImage(image, (SIDE - w) / 2, (SIDE - h) / 2, w, h);
  // Different SVG viewBoxes include different amounts of transparent padding.
  // Size the visible symbol on the cloth, retaining its aspect ratio.
  const pixels = c.getImageData(0, 0, SIDE, SIDE).data;
  let left = SIDE, right = 0, top = SIDE, bottom = 0, brightest = 0;
  for (let i = 0; i < pixels.length; i += 4) {
    if (pixels[i + 3]! < 32) continue;
    const x = (i / 4) % SIDE, y = Math.floor(i / 4 / SIDE);
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
    brightest = Math.max(brightest, pixels[i]!, pixels[i + 1]!, pixels[i + 2]!);
  }
  if (left > right) throw new Error("Empty uniform symbol");
  // The square is the whole print of the approved shirt: the symbol fills it as the approved pictures fill theirs.
  const fit = (SIDE * 120 / 128) / Math.max(right + 1 - left, bottom + 1 - top);
  c.clearRect(0, 0, SIDE, SIDE);
  const x = (SIDE + (SIDE - w - left - right - 1) * fit) / 2;
  const y = (SIDE + (SIDE - h - top - bottom - 1) * fit) / 2;
  c.drawImage(image, x, y, w * fit, h * fit);
  // A currentColor mask decodes black outside the DOM. It is Claude's: give it the approved colour.
  if (brightest < 24) {
    c.globalCompositeOperation = "source-in";
    c.fillStyle = "#d97757";
    c.fillRect(0, 0, SIDE, SIDE);
  }
  c.globalCompositeOperation = "source-over";
  return new Uint8Array(c.getImageData(0, 0, SIDE, SIDE).data.buffer);
}

export function uniformUpdates(
  send: (marks: Mark[]) => void,
  decode: (source: string) => Promise<Uint8Array> = patch,
) {
  const cache = new Map<string, Promise<Uint8Array>>();
  let previous = "[]", revision = 0;
  return async (cast: Pilot["cast"], aliases: ReadonlyMap<string, string>) => {
    const groups = new Map<string, string[]>();
    for (const [id, { providerMark }] of Object.entries(cast ?? {})) {
      // Without a subscription the back carries the Hornhoof mark, as the chest always does.
      const source = providerMark && bundled(providerMark) ? providerMark : hornhoof;
      const people = groups.get(source) ?? [];
      people.push(aliases.get(id) ?? id);
      groups.set(source, people);
    }
    const signature = JSON.stringify([...groups]);
    if (previous === signature) return;
    const turn = ++revision;
    // Revoke immediately, including when decoding the replacement is slow or fails.
    if (previous !== "[]") send([]);
    previous = signature;
    if (!groups.size) return;
    const pixels = async (source: string) => {
      try {
        if (!cache.has(source)) cache.set(source, decode(source));
        return await cache.get(source)!;
      } catch {
        cache.delete(source);
        return null;
      }
    };
    const backs = [...groups].map(async ([source, people]) => {
      const rgba = await pixels(source);
      return rgba && { people, rgba };
    });
    // The chest is always ours, whoever wears the clothes and whatever their back says.
    const chest = pixels(hornhoof).then((rgba): Mark | null => rgba && { people: [], rgba, chest: true });
    const marks = await Promise.all([...backs, chest]);
    if (turn === revision) send(marks.filter((m) => m !== null));
  };
}
