/* A picture tinted only where its grey tint mask is light (#2034, Design's flags): `<picture>_t.png` beside it, the
   same size, 255 on the cloth and 0 on its outline, pole and crossbar. The engine draws the picture as drawn and over it
   the part the mask keeps, tinted, so a grey between 0 and 255 blends the two. */

/* The tint mask beside a picture: district.png -> district_t.png. */
export function tintMaskPath(path: string): string {
  return path.replace(/\.png$/, '_t.png');
}

/* RGBA pixels (straight alpha) kept by a grey mask of one byte per pixel: alpha times mask / 255, and the colour
   premultiplied by that alpha, ready for upload as premultiplied texels. */
export function maskedPremultiplied(rgba: Uint8ClampedArray, mask: Uint8ClampedArray): Uint8Array {
  const out = new Uint8Array(rgba.length);
  for (let p = 0; p < mask.length; p++) {
    const i = p * 4;
    const a = Math.round((rgba[i + 3]! * mask[p]!) / 255);
    out[i] = Math.round((rgba[i]! * a) / 255);
    out[i + 1] = Math.round((rgba[i + 1]! * a) / 255);
    out[i + 2] = Math.round((rgba[i + 2]! * a) / 255);
    out[i + 3] = a;
  }
  return out;
}
