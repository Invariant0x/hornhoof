import * as T from "three";
import type { V } from "#graphics";

export type Tools = {
  glow: (p: T.Object3D, color: number, pos: V, size: number, opacity?: number) => T.Sprite;
  lamp: (p: T.Object3D, pos: V, color: number, power: number, range: number) => T.PointLight;
};
