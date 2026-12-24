import * as T from "three";
import { point, type Parts, type Survey } from "./parts";
export function lights(ship: T.Group, t: Parts) {
  const lamps: Survey[] = [
    [493, 357, 223],
    [494, 467, 110],
    [603, 331, 222],
    [1015, 252, 190],
    [936, 615, 86],
    [585, 785, 69],
    [1312, 506, 162],
    [1371, 546, 155],
  ];
  const halos = lamps.map((q) => t.glow(ship, point(q), 0xff9e43, 79, 0.37));
  const chart = point([1355, 296, 210]);
  const data = new Float32Array(3 * 19),
    g = new T.BufferGeometry();
  g.setAttribute("position", new T.BufferAttribute(data, 3));
  const line = new T.Line(
    g,
    new T.LineBasicMaterial({
      color: 0xffd691,
      transparent: true,
      opacity: 0.78,
      depthWrite: false,
    }),
  );
  line.frustumCulled = false;
  ship.add(line);
  const radarCenter = point([1273, 282, 213]);
  const radGeo = new T.BufferGeometry().setFromPoints([
    radarCenter,
    radarCenter.clone(),
  ]);
  const radar = new T.Line(
    radGeo,
    new T.LineBasicMaterial({
      color: 0x9effcf,
      transparent: true,
      opacity: 0.57,
    }),
  );
  ship.add(radar);
  const dash = t.glow(ship, chart, 0xffb954, 108, 0.18);
  const warm = new T.PointLight(0xffac62, 2200, 360);
  warm.position.copy(point([941, 392, 174]));
  ship.add(warm);
  return (time: number, open: number) => {
    for (let i = 0; i < 19; i++) {
      const val = point([
        1330 + i * 3.14,
        292 +
          6.5 * Math.sin(time * 2 + i * 0.63) +
          3 * Math.cos(i * 3 + time * 3),
        217,
      ]);
      val.toArray(data, i * 3);
    }
    g.getAttribute("position").needsUpdate = true;
    const r = point([
      1273 + 22 * Math.sin(time * 1.7),
      282 - 22 * Math.cos(time * 1.7),
      213,
    ]);
    radGeo.getAttribute("position").setXYZ(1, r.x, r.y, r.z);
    radGeo.getAttribute("position").needsUpdate = true;
    dash.material.opacity = (0.21 + Math.sin(time * 1.5) * 0.068) * open;
    line.visible = radar.visible = open > 0.75;
    halos.forEach(
      (s, i) =>
        (s.material.opacity =
          (i < 4 ? open : 1) * (0.28 + 0.08 * Math.sin(time * 1.12 + i))),
    );
    warm.intensity = 1800 + 160 * Math.cos(time * 1.7);
  };
}
