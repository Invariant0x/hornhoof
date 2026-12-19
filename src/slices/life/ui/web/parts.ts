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

export type Tools = {
  glow: (p: T.Object3D, color: number, pos: V, size: number, opacity?: number) => T.Sprite;
  lamp: (p: T.Object3D, pos: V, color: number, power: number, range: number) => T.PointLight;
};
