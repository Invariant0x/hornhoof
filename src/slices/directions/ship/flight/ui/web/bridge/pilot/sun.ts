import * as T from "three";
import { film } from "./film";
import { reveal } from "./section";

function beam(direction: readonly [number, number, number], color: number, power: number) {
  const light = new T.DirectionalLight(color, power);
  const [x, y, z] = direction;
  // Parent uses glTF axes and is turned -90 degrees about the vertical.
  light.target.position.set(0, .86, .605);
  light.position.set(z, y, -x).add(light.target.position);
  return light;
}

function shadowState(view: T.Vector4, roof: boolean) {
  const side = (n: number) => Math.round(2 * reveal(n, view.w));
  return Number(roof) * 81 + side(view.x) * 27 + side(-view.x) * 9 + side(view.z) * 3 + side(-view.z);
}

export function sunlight(parent: T.Group, renderer: T.WebGLRenderer) {
  const key = beam(film.key.direction, film.key.color, film.key.open);
  const rim = beam(film.rim.direction, film.rim.color, film.rim.power);
  key.castShadow = true;
  const resolution = Math.min(renderer.capabilities.maxTextureSize, innerWidth < 900 ? 1024 : 2048);
  key.shadow.mapSize.setScalar(resolution);
  Object.assign(key.shadow.camera, { left: -6.1, right: 6.1, top: 6.3, bottom: -6.3, near: 5, far: 36 });
  key.shadow.camera.updateProjectionMatrix();
  key.shadow.normalBias = .009;
  key.shadow.bias = -.00009;
  key.shadow.radius = 2.2;
  parent.add(key, key.target, rim, rim.target);
  let previous = -1;
  return {
    update(view: T.Vector4, roof: boolean) {
      key.intensity = T.MathUtils.lerp(film.key.closed, film.key.open, view.w);
      // The directional shadow and the three working lights move with the
      // vessel. Refresh their maps only when a cut crosses a major section.
      const next = shadowState(view, roof);
      if (previous !== next) renderer.shadowMap.needsUpdate = true;
      previous = next;
    },
    dispose() {
      key.dispose();
      rim.dispose();
      parent.remove(key, key.target, rim, rim.target);
    },
  };
}
