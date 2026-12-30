import { BufferGeometry, CatmullRomCurve3, Color, Euler, Float32BufferAttribute, Vector3 } from "three";
import { cableRings, cableStart } from "./pose";

export type Finish = readonly [rgb: number, surface: number];
type XYZ = [number, number, number];
type Section = [height: number, radius: number, depth?: number, shift?: number, shade?: number];
const zero: XYZ = [0, 0, 0];
const tau = Math.PI * 2;
const power = (v: number, exponent: number) => Math.sign(v) * Math.abs(v) ** exponent;

// All sections below are in millimetres. Joining their rings in one indexed
// mesh keeps seams, patches, cuff closures and even screw heads in one draw.
export function tailor() {
  const positions: number[] = [], colors: number[] = [], parts: number[] = [], indices: number[] = [];
  const color = new Color();
  const v = new Vector3();
  let joint = 0;

  function surface(
    material: Finish, at: XYZ, turns: XYZ, rows: number, count: number,
    point: (i: number, j: number, angle: number, v: Vector3) => number,
    caps = true,
  ) {
    const base = positions.length / 3;
    const orientation = new Euler(...turns);
    color.setHex(material[0]);
    for (let i = 0; i < rows; i++) {
      for (let j = 0; j < count; j++) {
        const shade = point(i, j, (j / count) * tau, v);
        if (turns !== zero) v.applyEuler(orientation);
        positions.push((at[0] + v.x) / 1000, (at[1] + v.y) / 1000, (at[2] + v.z) / 1000);
        colors.push(color.r * shade, color.g * shade, color.b * shade);
        parts.push(joint, material[1]);
        if (i === 0) continue;
        const a = base + (i - 1) * count + j;
        const b = j + 1 === count ? a + 1 - count : a + 1;
        indices.push(a, b, a + count, b, b + count, a + count);
      }
    }
    if (caps) {
      const top = base + (rows - 1) * count;
      for (let j = 1; j < count - 1; j++) {
        indices.push(base, base + j + 1, base + j, top, top + j, top + j + 1);
      }
    }
  }

  function loft(
    m: Finish, at: XYZ, sections: Section[], sides = 16, exponent = 1,
    turns: XYZ = zero, fold = 0,
  ) {
    surface(m, at, turns, sections.length, sides, (i, _j, a, p) => {
      const [y, r, d = r, z = 0, shade = 1] = sections[i]!;
      const wave = fold * Math.sin((Math.PI * i) / (sections.length - 1));
      const wrinkle = wave * (Math.sin(a * 3 + i) + 0.5 * Math.sin(a * 5 - i * 0.83));
      p.set(
        (r + wrinkle) * power(Math.sin(a), exponent),
        y + wave * Math.sin(a * 2 + i * 0.42),
        z + (d + wrinkle) * power(Math.cos(a), exponent),
      );
      return shade;
    });
  }

  function band(m: Finish, at: XYZ, r: number, h: number, d = r, turns: XYZ = zero, sides = r < 40 ? 12 : 16) {
    const b = Math.min(3, h * 0.26, r * 0.14, d * 0.14);
    loft(m, at, [
      [-h / 2, r - b, d - b], [-h / 2 + b, r, d],
      [h / 2 - b, r, d], [h / 2, r - b, d - b],
    ], sides, 1, turns);
  }

  // Rounded face and bevel of a formed plate. Its broad face is in the XY plane.
  function panel(m: Finish, at: XYZ, w: number, h: number, depth: number, radius: number, turns: XYZ = zero) {
    const r = Math.min(radius, w / 2, h / 2);
    const b = Math.min(4, r * 0.7, depth * 0.29);
    const n = r >= 10 ? 3 : 2;
    const rows = depth <= 8 || r <= 3 ? 2 : 4;
    surface(m, at, turns, rows, n * 4, (row, j, _a, p) => {
      const i = rows === 2 ? row * 3 : row;
      const quadrant = Math.floor(j / n);
      const a = (quadrant + (j % n) / (n - 1)) * (Math.PI / 2);
      const radius = i === 0 || i === 3 ? r - b : r;
      p.set(
        (quadrant === 0 || quadrant === 3 ? 1 : -1) * (w / 2 - r) + radius * Math.cos(a),
        (quadrant < 2 ? 1 : -1) * (h / 2 - r) + radius * Math.sin(a),
        (i < 2 ? -1 : 1) * (depth / 2 - (i === 1 || i === 2 ? b : 0)),
      );
      return i === 1 || i === 2 ? 0.86 : 1;
    });
  }

  function braid(m: Finish, path: XYZ[], radius: number, steps = path.length * 2, count = 8) {
    const spline = new CatmullRomCurve3(path.map((v) => new Vector3(...v)));
    const frames = spline.computeFrenetFrames(steps, false);
    const points = spline.getSpacedPoints(steps);
    surface(m, zero, zero, steps + 1, count, (i, _j, a, p) => {
      p.copy(points[i]!).addScaledVector(frames.normals[i]!, radius * Math.cos(a))
        .addScaledVector(frames.binormals[i]!, radius * Math.sin(a));
      return 1;
    });
  }

  function build(cable: Finish) {
    const start = positions.length / 3;
    surface(cable, zero, zero, cableRings, 10, (i, _j, a, p) => {
      joint = cableStart + i;
      p.set(12 * Math.sin(a), 0, 12 * Math.cos(a));
      return i % 4 === 1 ? 0.58 : 1;
    }, false);
    const geometry = new BufferGeometry();
    geometry.setIndex(indices);
    geometry.setAttribute("position", new Float32BufferAttribute(positions, 3));
    geometry.setAttribute("dye", new Float32BufferAttribute(colors, 3));
    geometry.setAttribute("part", new Float32BufferAttribute(parts, 2));
    geometry.computeVertexNormals();
    // The hose rings occupy one plane until their joints are applied.
    const normals = geometry.getAttribute("normal");
    for (let i = start; i < normals.count; i++) {
      const a = ((i - start) / 10) * tau;
      normals.setXYZ(i, Math.sin(a), 0, Math.cos(a));
    }
    return geometry;
  }

  return { bind(id: number) { joint = id; }, surface, loft, band, panel, braid, build };
}
