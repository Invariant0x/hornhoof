// This helper only runs in the offline art studio. Its inputs are four
// numbered, fictional portrait sheets, never personal pictures or profiles.
// SHA-256 pins the exact approved sheets and the studio model.
const sheets = [
  "88b5bc51c79fa950ce37c33e00a07d8de52ff6552af397ce0887b00d7bdd884e",
  "500f34d503413ee4e96ff16ea6e5310725855e234c1ee96428c6db53f68adff4",
  "df151138b7c31649f7895bd0742b01ce65156229c0a6d938ec642692fd8c249d",
  "16d2ac20763d2e61aa0562b0f5d7be1c551f884609743b6e804239899819e67a",
];
async function validate(data, expected) {
  const digest = await crypto.subtle.digest("SHA-256", data);
  const hash = Array.from(new Uint8Array(digest), (n) => n.toString(16).padStart(2, "0")).join("");
  if (hash !== expected) throw Error("Unexpected art input. Check the source hashes before baking.");
}
export async function bakeCatalogue({ FaceLandmarker, FilesetResolver, wasm, model, images, heads }) {
  if (images.length !== 4 || heads.length !== 2)
    throw Error("Expected four 5×5 sheets and two head calibration sets.");
  await validate(model, "64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff");
  for (let k = 0; k < 4; k++) await validate(images[k], sheets[k]);
  const tool = await FaceLandmarker.createFromOptions(await FilesetResolver.forVisionTasks(wasm), {
    baseOptions: { modelAssetBuffer: new Uint8Array(model), delegate: "CPU" },
    runningMode: "IMAGE",
    numFaces: 1,
    minFaceDetectionConfidence: 0.35,
    minFacePresenceConfidence: 0.38,
  });
  const frames = [],
    inputs = [];
  try {
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    for (const file of images) {
      const src = await createImageBitmap(new Blob([file], { type: "image/png" }));
      frames.push(src);
      const side = Math.round(src.width / 5);
      canvas.width = canvas.height = side;
      for (let k = 0; k < 25; k++) {
        ctx.drawImage(src, (k % 5) * side, Math.floor(k / 5) * side, side, side, 0, 0, side, side);
        const marks = tool.detect(canvas).faceLandmarks[0];
        if (!marks) throw Error("The game portrait at " + inputs.length + " needs recalibration.");
        inputs.push(marks.map(({ x, y }) => [x, y]));
      }
    }
    const triangles = FaceLandmarker.FACE_LANDMARKS_TESSELATION.map((e) => e.start);
    return tones({ heads, inputs, triangles, frames });
  } finally {
    tool.close();
    for (const frame of frames) frame.close();
  }
}

/** Bake surface colour and fine pigment from four fictional catalogue sheets.
 * The input is the Studio sheet data. The output has no eye or mouth pixels.
 * Off-line only, invoked from the local studio tooling described in README.
 */
function tones({ heads, inputs, triangles, frames }) {
  const W = 160,
    H = 192;
  const min = (a, b) => Math.min(a, b),
    max = (a, b) => Math.max(a, b);
  const clamp = (k, lo = 0, hi = 1) => min(hi, max(lo, k));
  const ease = (x, a, b) => {
    const k = clamp((x - a) / (b - a));
    return k * k * (3 - 2 * k);
  };
  const td = Array.from({ length: W * H }, (_, i) => i);
  const hide = new Set([9, 24, 42, 44, 52, 56, 59, 61, 65, 68, 71, 83, 87, 94, 98]);
  // Precompute the interpolation stencils on the model heads. Inputs are
  // projected along deck +X with a 338 mm by 338 mm orthographic camera.
  function setup(head, triangles) {
    const uv = head.map(([u, v]) => [(u - 0.5) * 338 + 80, (v - 0.5) * 338 + 77]);
    const map = [];
    for (let k = 0; k < triangles.length; k += 3) {
      const [i, j, h] = triangles.slice(k, k + 3);
      const [x0, y0] = uv[i],
        [x1, y1] = uv[j],
        [x2, y2] = uv[h];
      const d = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
      if (Math.abs(d) < 0.015) continue;
      const sx = Math.floor(Math.min(x0, x1, x2)),
        sy = Math.floor(Math.min(y0, y1, y2));
      const ex = Math.ceil(Math.max(x0, x1, x2)),
        ey = Math.ceil(Math.max(y0, y1, y2));
      for (let y = sy; y < ey; y++)
        for (let x = sx; x < ex; x++) {
          const a = ((x + 0.5 - x0) * (y2 - y0) - (y + 0.5 - y0) * (x2 - x0)) / d;
          const b = ((x1 - x0) * (y + 0.5 - y0) - (y1 - y0) * (x + 0.5 - x0)) / d;
          if (a < 0 || b < 0 || a + b > 1 || x < 0 || x >= W || y < 0 || y >= H) continue;
          map.push({ u: x + y * W, i, j, h, a, b });
        }
    }
    return map;
  }
  // Low frequency colour balances the two sides of the face independently
  // of studio lighting. Neutral pixels are ignored near cutouts.
  function blur(p, w) {
    const work = new Float32Array(W * H),
      result = new Float32Array(W * H);
    for (let k = 0; k < 2; k++) {
      for (let y = 0; y < H; y++) {
        let v = 0;
        for (let x = -w; x < W; x++) {
          v += p[y * W + min(W - 1, x + w)] || 0;
          if (x > w) v -= p[y * W + x - w - 1] || 0;
          if (x >= 0) work[x + y * W] = v / (2 * w + 1);
        }
      }
      for (let x = 0; x < W; x++) {
        let v = 0;
        for (let y = -w; y < H; y++) {
          v += work[min(H - 1, y + w) * W + x];
          if (y > w) v -= work[(y - w - 1) * W + x];
          if (y >= 0) result[x + y * W] = v / (2 * w + 1);
        }
      }
      p = result;
    }
    return result;
  }
  function sample(buffer, side, x, y, channel) {
    const a = clamp(x * side - 0.5, 0, side - 1.01),
      b = clamp(y * side - 0.5, 0, side - 1.01);
    const i = Math.floor(a),
      j = Math.floor(b);
    const u = a - i,
      v = b - j;
    const k = (j * side + i) * 4 + channel;
    return (
      (buffer[k] * (1 - u) + buffer[k + 4] * u) * (1 - v) +
      (buffer[k + 4 * side] * (1 - u) + buffer[k + 4 * side + 4] * u) * v
    );
  }
  function card(raw, side, m, links, id) {
    const female = (Math.floor(id / 5) % 5) % 2 === 0;
    const N = W * H,
      light = new Float32Array(N),
      red = new Float32Array(N),
      skin = new Uint8ClampedArray(N * 4);
    let centre = 0,
      weight = 0;
    for (const { u, i, j, h, a, b } of links) {
      const x = (1 - a - b) * m[i][0] + a * m[j][0] + b * m[h][0],
        y = (1 - a - b) * m[i][1] + a * m[j][1] + b * m[h][1];
      const r = sample(raw, side, x, y, 0),
        g = sample(raw, side, x, y, 1),
        blue = sample(raw, side, x, y, 2);
      const l = 0.327 * r + 0.553 * g + 0.12 * blue;
      if (l < 7) continue;
      light[u] = l;
      red[u] = (r - blue) / (l + 65);
      const off = Math.abs((u % W) - 80),
        t = Math.floor(u / W) - 65;
      if (off < 44 && t >= 16 && t < 43 && l > 31) {
        centre += l;
        weight++;
      }
    }
    centre /= max(1, weight);
    const validWeight = blur(
      light.map((x) => (x ? 1 : 0)),
      6,
    );
    const blurSmall = blur(
      light.map((n) => n || centre),
      3,
    );
    const shape = blur(
      light.map((n) => n || centre),
      10,
    );
    for (const i of td) {
      const x = Math.abs((i % W) - 79.5),
        y = Math.floor(i / W) - 64.5;
      const valid = light[i] > 0 && shape[i] > 10;
      let factor = valid ? 1 : 0;
      // Fade hair, ears, brows, glasses and all moving facial features.
      const edge = Math.hypot(x / 70, (y - 19) / 80);
      factor *= 1 - ease(edge, 0.635, 0.981);
      factor *= ease(validWeight[i], 0.7, 0.968);
      factor *= ease(y, -46, -24);
      factor *= 1 - ease(x, female ? 35 : 45, female ? 54 : 64);
      factor *= 1 - 0.86 * ease(x, 27, 47) * (1 - ease(y, -3, 27)) * (female ? 1 : 0);
      factor *= 0.66 + 0.34 * ease(light[i], 0.3 * centre, 0.55 * centre);
      const lens = hide.has(id);
      const lip = Math.hypot(x / 28, (y - (female ? 64 : 73)) / 11);
      factor *= ease(lip, 0.91, 1.35);
      const eye = Math.hypot((x - 32) / (lens ? 33 : 18), y / (lens ? 26 : 8));
      factor *= ease(eye, 0.9, 1.37);
      factor *= 0.06 + 0.94 * ease(Math.hypot((x - 31) / 25, (y + 17) / 6), 0.87, 1.5);
      if (lens && y <= 3 && x < 13) factor *= ease(-y, 3, 18);
      const detail = (light[i] - blurSmall[i]) / (shape[i] + 47);
      const medium = (blurSmall[i] - shape[i]) / (shape[i] + 67);
      const depth = clamp((shape[i] - centre) / (centre + 53), -0.5, 0.5);
      const local = clamp(1.03 * detail + 0.49 * medium + 0.29 * depth, -0.56, 0.49);
      const blush = clamp(red[i] - 0.197, -0.12, 0.18);
      const body = clamp(0.5 + local * 0.65 * factor);
      skin[4 * i] = 255 * (body + 0.26 * blush * factor);
      skin[4 * i + 1] = 255 * (body - 0.05 * blush * factor);
      skin[4 * i + 2] = 255 * (body - 0.21 * blush * factor);
      skin[4 * i + 3] = 255;
    }
    function dist(i, j) {
      return Math.hypot(m[i][0] - m[j][0], m[i][1] - m[j][1]);
    }
    const openness = 0.5 * (dist(159, 145) / dist(33, 133) + dist(386, 374) / dist(263, 362));
    const mouth = dist(61, 291) / (dist(33, 263) + 0.001);
    const arch = (dist(105, 159) + dist(334, 386)) / (dist(33, 133) + dist(263, 362));
    const angle = (a, b) => Math.atan2(m[a][1] - m[b][1], m[a][0] - m[b][0]);
    const lipDepth = (dist(0, 13) + dist(14, 17)) / (dist(33, 263) + 0.001);
    const tilt = (angle(133, 33) - angle(263, 362)) * 0.5;
    const smile = (angle(13, 61) - angle(291, 13)) * 0.5;
    const eyeSpan = (dist(133, 33) + dist(263, 362)) / (dist(33, 263) + 0.001);
    const casts = [openness, mouth, arch, lipDepth, tilt, smile, eyeSpan].map(
      (n) => Math.round(n * 1000) / 1000,
    );
    return { skin, casts };
  }
  {
    const atlas = document.createElement("canvas");
    atlas.width = 10 * W;
    atlas.height = 10 * H;
    const dst = atlas.getContext("2d", { alpha: false });
    const src = document.createElement("canvas"),
      ctx = src.getContext("2d", { willReadFrequently: true });
    const bases = heads.map((h) => setup(h, triangles));
    const guide = [];
    for (let j = 0; j < 4; j++) {
      const source = frames[j];
      const side = Math.round(source.width / 5);
      src.width = src.height = side;
      for (let k = 0; k < 25; k++) {
        const id = 25 * j + k;
        ctx.drawImage(source, (k % 5) * side, Math.floor(k / 5) * side, side, side, 0, 0, side, side);
        const { skin, casts } = card(
          ctx.getImageData(0, 0, side, side).data,
          side,
          inputs[id],
          bases[Math.floor(k / 5) % 2],
          id,
        );
        dst.putImageData(new ImageData(skin, W, H), (id % 10) * W, Math.floor(id / 10) * H);
        guide.push(casts);
      }
    }
    return { guide, atlas: atlas.toDataURL("image/webp", 0.922) };
  }
}
