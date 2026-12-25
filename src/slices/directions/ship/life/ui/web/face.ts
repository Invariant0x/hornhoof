import { eyeCards, hairCards } from "./styles";
import { portraitDetails } from "./portrait-detail";
import { form, beardMask } from "./anatomy";
import * as T from "three";
import type { Figure } from "./crew";
import type { V } from "#graphics";

const { PI, sin, cos, sqrt, exp, abs, max } = Math;
const blend = T.MathUtils.lerp;
const smooth = T.MathUtils.smoothstep;
const sides = [-1, 1] as const;
function mix(a: number, b: number, weight: number) {
  return new T.Color(a).lerp(new T.Color(b), weight).getHex();
}
function shade(color: number, light: number) {
  return new T.Color(color).multiplyScalar(light).getHex();
}
function bump(x: number, y: number) {
  return exp(-(x * x + y * y));
}

// All dimensions are in metres. The x axis points forward, y is up and z
// runs from temple to temple. The base head and the eyelids share a surface.
export function face(f: Figure) {
  const neck = f.bone("neck");
  const head = f.bone("head");
  const { skin, hair, fine, seed, headWidth, iris, beard } = f.look;
  const mouth = fine ? -0.0675 : -0.0716;
  const headData = form(fine).head;
  const skinBase = new T.Color(skin),
    color = new T.Color();
  // Keep the lip colour relative to the actual complexion, including the
  // darkest portraits. The same tone continues into the inner corners.
  const lips = skinBase.clone().multiply(new T.Color(0xd79191)).lerp(
    new T.Color(fine ? 0x994f4a : 0x7f433d), fine ? 0.42 : 0.27,
  );
  const cheeks = new T.Color(0xca6355),
    hairColor = new T.Color(hair);
  const darkerSkin = shade(skin, 0.56);
  const browTone = mix(hair, 0x241711, f.look.gray ? 0.66 : 0.39);
  const eyeDepth = fine ? 0.0848 : 0.08475;
  const size = fine ? 0.01258 : 0.01224;
  const jawWidth = (((seed >>> 4) & 15) - 7.5) * 0.0045;
  const bridgeWidth = (((seed >>> 11) & 15) - 7.5) * 0.011;
  const hairline = 0.06 + ((seed % 11) - 5) * 0.0013;
  f.material(1);
  f.template(
    headData,
    (x, y, z, tag, vertex) => {
      const s = abs(z),
        front = smooth(x, 0.054, 0.095);
      const lipEdge = mouth + 0.0029 * Math.pow(s / 0.024, 2);
      const weight = smooth(x, 0.097, 0.112) * (1 - smooth(s, 0.018, 0.026));
      const upperLip = 1 - smooth(y - lipEdge, 0.004, 0.0104);
      const lowerLip = smooth(y - lipEdge, -0.011, -0.007);
      const lip = upperLip * lowerLip * weight;
      color.copy(skinBase);
      const cheek = bump((y + 0.027) / 0.017, (s - 0.044) / 0.019) * front;
      const socket = bump((y - 0.002) / 0.014, (s - 0.032) / 0.02) * front;
      const nasal = bump((y + 0.042) / 0.004, (s - 0.009) / 0.007) * smooth(x, 0.101, 0.117);
      const shadeJaw = smooth(-y, 0.07, 0.135) * (1 - smooth(x, 0.043, 0.114));
      const beardLine = -0.089 + 0.052 * smooth(s, 0.022, 0.076);
      const mustache =
        front * bump((y - mouth - 0.015 + 0.013 * smooth(s, 0.007, 0.03)) / 0.007, z / 0.028);
      const roots = f.look.fullBeard ? beardMask(vertex) : 0;
      const stubble = beard
        ? max(
            roots * 0.91,
            mustache,
            (1 - smooth(y, beardLine - 0.021, beardLine + 0.018)) *
              smooth(x, -0.022, 0.054) *
              (1 - smooth(-y, 0.102, 0.128)),
          )
        : 0;
      color
        .lerp(cheeks, 0.21 * cheek + 0.14 * nasal)
        .lerp(hairColor, (f.look.fullBeard ? 0.5 : 0.28) * stubble)
        .lerp(lips, lip * (fine ? 0.78 : 0.58));
      // A rooted hairline under the transparent cards prevents the scalp
      // showing through at a distance. Leave the helix of the ear exposed.
      const temple = smooth(s, 0.046, 0.079);
      const contour = blend(-0.057, hairline, smooth(x, -0.05, 0.067))
        - 0.013 * temple + 0.003 * sin(128 * z + seed % 17);
      const root = smooth(y, contour - 0.008, contour + 0.005)
        * (1 - smooth(s, 0.074, 0.085) * (1 - smooth(y, -0.024, 0.02)));
      color.lerp(hairColor, root * (f.look.shaved ? 0.15 : 0.88));
      let tone = 1.027 - 0.197 * socket - 0.26 * shadeJaw - 0.21 * nasal - 0.063 * stubble;
      tone -= lip * (0.41 * bump((y - lipEdge) / 0.002, 0) + 0.24 * smooth(y, lipEdge, lipEdge + 0.004));
      if (f.look.fullBeard) {
        const fullness = stubble * smooth(-y, 0.057, 0.088) * (1 - smooth(-y, 0.118, 0.132));
        x += (0.009 * fullness + roots * 0.003) * smooth(x, 0.02, 0.1);
        x += 0.0037 * mustache;
        z *= 1 + 0.069 * fullness + 0.027 * roots;
        y -= 0.01 * fullness;
      }
      if (tag === 7 || tag === 8) tone *= 0.33;
      if (tag === 2 || tag === 3) tone *= 0.43;
      if (tag === 4 || tag === 5) {
        tone *= 0.78;
        color.lerp(cheeks, 0.24);
      }
      // Shape the bridge, cheek and jaw independently; retain the calibrated
      // eye corners and the cartilage at the edge of the original ears.
      z *= 1 + bridgeWidth * front * bump(z / 0.018, (y + 0.029) / 0.019);
      z *= 1 + jawWidth * bump((s - 0.047) / 0.036, (y + 0.081) / 0.026);
      y -= bump((s - 0.023) / 0.046, (y + 0.096) / 0.028) * front * (fine ? 0.0018 : 0.0033);
      const orbital =
        smooth(x, 0.066, 0.095) *
        (1 - smooth(abs(s - 0.032), 0.008, 0.024)) *
        (1 - smooth(abs(y), 0.005, 0.015));
      // Follow the original portrait's eyelid aperture. Conform the orbital
      // skin around the iris so blinking retains a single eyelid outline.
      const pinch = orbital * (1 - f.look.aperture);
      y *= 1 - pinch;
      const across = s - 0.0328;
      y += orbital * across * f.look.tilt;
      z += Math.sign(z) * across * (f.look.eyeSpan - 1) * orbital;
      x += 0.0026 * pinch;
      const aroundLips = bump((y - mouth) / 0.015, z / 0.036) * front;
      z *= 1 + aroundLips * (f.look.smile - 1) * 1.82;
      y += aroundLips * (y - mouth) * (f.look.lipDepth - 1);
      x += lip * (f.look.lipDepth - 1) * 0.0052;
      x += lip * (0.00185 + 0.0017 * bump((y - lipEdge + 0.005) / 0.003, z / 0.016));
      // Individual jawline and a slight lift at the corners of the lips.
      y +=
        front *
        bump((s - 0.022) / 0.012, (y - mouth) / 0.013) *
        ((fine ? 0.00395 : 0.003) * f.look.smile + f.look.expression * 0.37);
      x += front * bump(z / 0.017, (y + 0.026) / 0.021) * (((seed >> 9) & 7) - 3) * 0.0011;
      if (y < -0.034)
        x += front * bump(z / 0.033, (y + 0.099) / 0.017) * (((seed >> 6) & 7) - 3) * 0.0013;
      const cheekWidth = ((f.look.seed % 5) - 2) * 0.0014;
      z += Math.sign(z) * cheekWidth * bump((s - 0.061) / 0.024, (y + 0.029) / 0.029);
      z *= headWidth * (1 - (fine ? 0.052 : 0.009) * smooth(-y, 0.025, 0.097));
      const neckWeight = smooth(-y, 0.056, 0.127) * (1 - smooth(x, 0.038, 0.078));
      x = blend(x, x * 0.79 - 0.012, neckWeight);
      z *= 1 - 0.102 * neckWeight;
      y -= neckWeight * 0.021;
      return [x, y, z, color, tone, neckWeight];
    },
    neck,
  );
  // Eyeballs sit inside the sculpted orbital rim. Eyelids compress their
  // exposed surface to the underlying lid in the existing blink animation.
  const lids = f.bone("eyelids");
  const pupil = f.bone("gaze");
  for (const s of sides) {
    f.resume(head);
    f.material(1);
    const center = 0.0328 * s * headWidth;
    f.oval(darkerSkin, eyeDepth - 0.00056, 0, center, size, size * 0.964, size, 18);
    f.material(3);
    const upperEdge: V[] = [];
    for (let i = 0; i <= 18; i++) {
      const t = i / 18;
      const tilt = (t - 0.5) * 0.0286 * f.look.tilt;
      const h = (0.0058 * sin(t * PI) - 0.0014 + 0.0015 * t) * f.look.aperture + tilt;
      upperEdge.push([
        0.0961 + 0.0032 * sin(t * PI) - 0.0051 * t * t + 0.0015 * (1 - f.look.aperture),
        h,
        (0.0329 + 0.0286 * (t - 0.5) * f.look.eyeSpan) * s * headWidth,
      ]);
    }
    f.cord(mix(browTone, 0x211616, 0.54), fine ? 0.00071 : 0.00064, upperEdge, 5, 0.79);
    f.resume(lids);
    f.material(2);
    f.oval(0xc3b9aa, eyeDepth, 0, center, size, 0.01187, 0.0132, 22);
    f.resume(pupil);
    f.material(2);
    const irisRadius = fine ? 0.00656 : 0.00636;
    f.patch(
      32,
      11,
      (u, r) => {
        const a = u * 2 * PI;
        const dz = irisRadius * r * cos(a) - s * 0.00026;
        const y = -irisRadius * r * sin(a) + 0.00023;
        const x = eyeDepth + sqrt(max(0.000001, size * size - dz * dz - y * y));
        const c = r < 0.44 ? 0x0d0b09 : r > 0.902 ? 0x241f1c : shade(iris, 1.08);
        return [
          x + 0.00076,
          y,
          center + dz,
          c,
          (0.891 + 0.121 * sin(a * 12)) * (0.929 - 0.343 * sin(-a) * r),
        ];
      },
      true,
    );
    f.material(5);
    f.oval(0xfff7e6, eyeDepth + size + 0.00141, 0.00183, center - 0.00184, 0.00036, 0.00061, 0.00061, 8);
    f.oval(0x958879, eyeDepth + size + 0.0004, -0.0019, center + 0.0021, 0.00019, 0.00041, 0.00041, 6);
  }
  eyeCards(f, head, lids);
  hairCards(f, head, neck);
  f.resume(head);
  portraitDetails(f);
  if (f.look.headset) {
    f.material(4);
    f.oval(0x24292e, -0.011, -0.008, 0.089, 0.025, 0.032, 0.011, 12);
    f.oval(0xb58b51, -0.011, -0.008, 0.1, 0.016, 0.021, 0.004, 10);
    f.oval(0x293538, -0.011, -0.008, 0.104, 0.011, 0.015, 0.003, 10);
    f.material(5);
    f.oval(0x82dcd6, -0.01, 0.0, 0.107, 0.003, 0.0044, 0.0018);
    f.material(4);
    f.cord(
      0x272829,
      0.0027,
      [
        [-0.004, -0.019, 0.096],
        [0.037, -0.048, 0.086],
        [0.086, -0.07, 0.065],
        [0.113, -0.068, 0.035],
      ],
      7,
    );
    f.oval(0x363338, 0.113, -0.068, 0.035, 0.009, 0.0055, 0.008, 9);
  }
  return { head, lids, neck, pupil };
}
