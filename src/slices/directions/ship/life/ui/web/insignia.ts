import * as T from "three";
import { texture } from "#graphics";

const span = 4;
const cell = 160;

// The host chooses an emblem from its own provider assets. A member record
// must never cause a network request to an account or a third-party server.
function localAsset(source: string) {
  if (/^data:image\/(svg\+xml|png|webp)[,;]/i.test(source)) return true;
  if (typeof location === "undefined") return false;
  try {
    const url = new URL(source, location.href);
    return (
      url.origin === location.origin && (url.protocol === "https:" || url.protocol === "http:")
    );
  } catch {
    return false;
  }
}

function stitch(c: CanvasRenderingContext2D, image: HTMLImageElement, index: number) {
  const x = (index % span) * cell;
  const y = Math.floor(index / span) * cell;
  const scale = (cell - 42) / Math.max(1, image.naturalWidth, image.naturalHeight);
  const width = image.naturalWidth * scale,
    height = image.naturalHeight * scale;
  c.save();
  c.translate(x, y);
  c.drawImage(image, (cell - width) / 2, (cell - height) / 2, width, height);
  const pixels = c.getImageData(x, y, cell, cell).data;
  let luminance = 0,
    weight = 0;
  for (let i = 0; i < pixels.length; i += 4) {
    const a = pixels[i + 3]!;
    luminance += a * (0.213 * pixels[i]! + 0.715 * pixels[i + 1]! + 0.072 * pixels[i + 2]!);
    weight += a;
  }
  if (weight > 0) {
    // A contrasting cloth ground keeps a dark silhouette and a white mark
    // equally legible. Preserve the original provider colours and aspect.
    const dark = luminance / weight > 132;
    c.globalCompositeOperation = "destination-over";
    c.beginPath();
    c.roundRect(12, 12, cell - 24, cell - 24, 18);
    c.fillStyle = dark ? "#132433" : "#ffefd2";
    c.fill();
    c.globalCompositeOperation = "source-over";
    c.lineWidth = 7;
    c.strokeStyle = "#171c22";
    c.stroke();
    c.strokeStyle = "#c59655";
    c.lineWidth = 3;
    c.stroke();
    c.setLineDash([3, 3]);
    c.beginPath();
    c.roundRect(19, 19, cell - 38, cell - 38, 12);
    c.lineWidth = 1.4;
    c.strokeStyle = dark ? "#abb5b8" : "#726248";
    c.stroke();
  }
  c.restore();
}

// One atlas per crew. Index zero is deliberately blank, even while a
// texture is loading. A change of account updates the existing skinned mesh.
export function insignia() {
  const map = texture(span * cell, span * cell, () => {});
  map.flipY = false;
  map.colorSpace = T.SRGBColorSpace;
  map.anisotropy = 4;
  const slots = new Map<string, number>();
  const pending = new Set<HTMLImageElement>();
  function slot(source?: string) {
    if (!source) return 0;
    const known = slots.get(source);
    if (known) return known;
    if (slots.size >= span * span || !localAsset(source)) return 0;
    const index = slots.size;
    slots.set(source, index + 1);
    if (typeof Image !== "undefined") {
      const image = new Image();
      pending.add(image);
      image.onload = () => {
        pending.delete(image);
        const context = (map.image as HTMLCanvasElement).getContext("2d");
        if (context) {
          stitch(context, image, index);
          map.needsUpdate = true;
        }
      };
      image.onerror = () => pending.delete(image);
      image.src = source;
    }
    return index + 1;
  }
  function dispose() {
    for (const image of pending) image.onload = image.onerror = null;
    pending.clear();
    slots.clear();
    map.dispose();
  }
  return { map, slot, dispose };
}
