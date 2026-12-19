import * as T from "three";
export type V = [number, number, number];
export function group(parent: T.Object3D, x = 0, y = 0, z = 0) {
  const g = new T.Group();
  g.position.set(x, y, z);
  parent.add(g);
  return g;
}
export function texture(w: number, h: number, paint: (c: CanvasRenderingContext2D) => void) {
  const el = document.createElement("canvas");
  el.width = w;
  el.height = h;
  paint(el.getContext("2d")!);
  const map = new T.CanvasTexture(el);
  map.colorSpace = T.SRGBColorSpace;
  map.anisotropy = 4;
  return map;
}
export function workshop() {
  let seed = 1980;
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const glint = texture(128, 128, (c) => {
    const g = c.createRadialGradient(64, 64, 0, 64, 64, 64);
    ["#ffffffff", "#ffffff80", "#ffffff30", "#ffffff0d", "#ffffff00"].forEach((color, i) =>
      g.addColorStop([0, 0.12, 0.32, 0.62, 1][i]!, color),
    );
    c.fillStyle = g;
    c.fillRect(0, 0, 128, 128);
  });
  function glow(p: T.Object3D, color: number, pos: V, size: number, opacity = 0.55) {
    const o = new T.Sprite(
      new T.SpriteMaterial({
        map: glint,
        color,
        opacity,
        transparent: true,
        depthWrite: false,
        blending: T.AdditiveBlending,
        toneMapped: false,
      }),
    );
    o.position.set(...pos);
    o.scale.setScalar(size);
    p.add(o);
    return o;
  }
  function lamp(p: T.Object3D, pos: V, color: number, power: number, range: number) {
    const l = new T.PointLight(color, power, range, 1.75);
    l.position.set(...pos);
    p.add(l);
    return l;
  }
  return { rand, glow, lamp };
}
export type Tools = ReturnType<typeof workshop>;
