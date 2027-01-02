import * as T from "three";
import data from "./styles.json";
import { unpack } from "./packed";
import type { Figure } from "./crew";
import type { Appearance } from "./appearance";
type Style = keyof typeof data.cards;
const { smoothstep, lerp } = T.MathUtils;
const shapes = new Map<Style, Int16Array>();
function geometry(style: Style) {
  let words = shapes.get(style);
  if (!words) {
    words = new Int16Array(unpack(data.cards[style].data).buffer);
    shapes.set(style, words);
  }
  return words;
}
function styleFor(look: Appearance): Style {
  const p = look.portrait;
  if (look.braid) return p === 4 ? "long01" : "braid01";
  if (look.locs || [2, 25, 30, 36, 47, 54, 62, 72, 77, 91, 97].includes(p)) return "afro01";
  if ([6, 17].includes(p)) return "short02";
  if ([14, 28, 78].includes(p)) return "bob01";
  if (look.bangs) return "ponytail01";
  if (look.fine && (look.style === "waves" || look.style === "curls" || [0, 23, 73].includes(p)))
    return "long01";
  if (look.style === "bun") return "ponytail01";
  return look.style === "crop" || [5, 32, 55, 67].includes(p) ? "short01" : "short02";
}

export function hairCards(f: Figure, head: T.Bone, neck: T.Bone) {
  const look = f.look;
  const { headWidth, fine } = look;
  if (look.shaved) return;
  const style = look.accessory ? (fine ? "ponytail01" : "short01") : styleFor(look);
  f.resume(head);
  f.material(style === "afro01" ? 11 : 8);
  f.card(geometry(style), data.cards[style].index, look.hair, neck, (x, y, z) => {
    const a = Math.abs(z);
    if (style === "bob01" || style === "braid01") {
      const front = smoothstep(x, 0.027, 0.067) * (1 - smoothstep(a, 0.057, 0.087));
      const drape = 0.043 + 0.021 * Math.cos((z + 0.026) * 27);
      if (y < drape) y = lerp(y, drape + 0.119 * y, front);
      if (x < 0.025 && y < -0.012) y = -0.012 + (y + 0.012) * 0.43;
      x -= 0.011 * smoothstep(x, 0.04, 0.12);
    }
    const trail = style === "long01" || style === "braid01" || style === "ponytail01";
    const scalp = 1 - smoothstep(y, 0.077, 0.124);
    const bulk = fine ? 1 : 1.04;
    let width = headWidth * bulk;
    if (style === "long01") width *= 1.064;
    if (style === "short02" && !fine) width *= 1.016;
    const long = style === "long01";
    if (trail && y < -0.051) y = -0.051 + (y + 0.051) * (long ? 0.566 : 0.947);
    const hem = smoothstep(-y, 0.043, 0.156);
    if (trail) {
      const wave = Math.sin(33 * y + z * 26);
      const back = -0.156 - 0.011 * wave + 0.009 * Math.cos(13 * y);
      const drape = back + (x + 0.115) * 0.431;
      x = lerp(x, drape, hem);
      z *= 1 + hem * (0.048 * Math.cos(y * 19));
    }
    const root = 1 - smoothstep(y, -0.065, 0.021);
    const spread = style === "ponytail01" ? 0.007 : 0.004;
    x = (x - 0.011) * bulk + 0.011 + spread * (x < 0 ? -1 : 1) * smoothstep(Math.abs(x), 0.021, 0.096);
    y += 0.004 * smoothstep(y, 0.042, 0.102);
    z *= width + 0.025 * scalp * (1 - root);
    if (look.accessory) {
      // The cap covers the crown, not the sideburns, nape or ponytail.
      const under = smoothstep(y, -0.024, 0.041);
      x *= 1 - 0.118 * under;
      y -= 0.019 * under;
      z *= 1 - 0.12 * under;
    } else if (style === "short02" || style === "short01") {
      // Vary the part without sliding the roots off the head.
      const fringe = smoothstep(x, 0.04, 0.1) * smoothstep(y, 0.014, 0.055);
      const sweep = look.seed & 1 ? 1 : -1;
      y += fringe * (0.007 + sweep * 0.116 * z + 0.002 * Math.sin(93 * z + look.seed % 13));
      z += fringe * sweep * 0.01;
    }
    return [x, y, z, trail ? 0.992 * hem : 0];
  });
  if (!look.accessory) faceLocks(f, look, style, neck);
}

function faceLocks(f: Figure, look: Appearance, style: Style, neck: T.Bone) {
  const { sin, cos, PI } = Math;
  const curly = look.style === "curls";
  const long = style === "long01";
  if (!long && style !== "ponytail01") return;
  const tint = new T.Color(look.hair),
    phase = look.seed % 52;
  f.material(3);
  for (const sign of [-1, 1]) {
    const sweeping = sign === (look.seed & 1 ? 1 : -1);
    const count = long ? 12 : 3;
    for (let n = 0; n < count; n++) {
      const center = n / count;
      const thin = n > count * 0.675;
      const size = long ? (thin ? 0.0012 : 0.0058 + 0.003 * sin(n * 4 + phase)) : 0.00095;
      const length = long ? 0.852 + 0.127 * sin(n * 1.16 + phase) : 0.446 + 0.042 * cos(phase + n);
      const shade = tint
        .clone()
        .multiplyScalar(0.966 + 0.24 * cos(n * 0.89 + phase))
        .getHex();
      const lock = 0.722 + 0.293 * center;
      const lateral = 0.021 * center + 0.008 * (sweeping ? 0 : 1);
      const control = [
        [0.038, 0.108, 0.003 + lateral],
        [0.082, 0.083, 0.018 + lateral],
        [0.102, 0.055, 0.026 + lateral],
        [0.092, 0.016, 0.054 + lateral],
        [0.074, -0.033, 0.071 + lateral * 0.778],
        [0.063, -0.094, 0.081 + lateral * 0.893],
        [0.083, -0.146, 0.09 + lateral],
        [0.118, -0.19, 0.086 + lateral * 1.12],
        [0.128, -0.266, 0.073 + lateral * 1.88],
        [0.117, -0.321, 0.061 + lateral * 1.81],
      ].map((p) => new T.Vector3(...p));
      const curve = new T.CatmullRomCurve3(control);
      const slots = 22;
      const samples = Array.from({ length: slots + 1 }, (_, i) => curve.getPoint((i / slots) * length));
      f.patch(
        4,
        slots,
        (u, t) => {
          const p = samples[Math.round(t * slots)]!;
          const k = t * length,
            amp = curly ? 0.009 : 0.003;
          const wave = amp * sin(k * (curly ? 27 : 15) + phase + center * 4) * sin(PI * t);
          const bend = 0.0036 * cos(k * 8.1 + n * 0.312 + sign);
          const spread = (u - 0.5) * size * 2 * (1 - t) ** 0.87;
          const vx =
            p.x +
            wave +
            0.006 * cos(n * 1.63 + phase) +
            bend +
            size * 0.75 * sin(PI * u) -
            0.011 * (1 - smoothstep(k, 0, 0.21));
          const vy = p.y + 0.005 * Math.sin(PI * t) * cos(phase + n * 0.771);
          const vz = (p.z + spread + 0.0023 * sin(n + phase) + wave * 0.761) * look.headWidth;
          return [vx, vy, vz * sign, shade, lock + 0.29 * sin(PI * u)];
        },
        false,
        sign > 0,
        { bone: neck, weight: (t) => smoothstep(t * length, 0.428, 0.724) },
      );
    }
  }
}
export function eyeCards(f: Figure, head: T.Bone, lids: T.Bone) {
  const look = f.look;
  const browCol = new T.Color(look.hair).lerp(new T.Color(0x291a16), look.gray ? 0.742 : 0.594).getHex();
  f.resume(head);
  f.material(10);
  f.card(geometry("eyebrow001"), 8, browCol, head, (x, y, z) => {
    const h = Math.abs(z);
    return [
      x + 0.0022 + smoothstep(h, 0.036, 0.065) * 0.002,
      y + 0.007 + look.brow,
      z * look.headWidth,
      0,
    ];
  });
  f.resume(lids);
  f.material(9);
  f.card(geometry("eyelashes01"), 7, 0x241913, lids, (x, y, z) => {
    const d = Math.abs(z) - 0.0329;
    return [
      x - 0.00003,
      (y + 0.0013) * look.aperture + look.tilt * d,
      Math.sign(z) * (0.0329 + d * look.eyeSpan) * look.headWidth,
      0,
    ];
  });
}
