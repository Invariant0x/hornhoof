import * as T from "three";
import { film } from "../pilot/film";

export type Panorama = { texture: T.Texture; basis: T.Matrix3 };

// Set the galactic equator in world space once at entry. After that, even a
// free orbit or a pan leaves the star field and all its reflections registered.
export function galaxyBasis(front: T.Vector3, aspect: number) {
  const right = new T.Vector3().crossVectors(front, new T.Vector3(0, 1, 0)).normalize();
  const up = new T.Vector3().crossVectors(right, front);
  const { right: shift, down, tilt, halfHeight, halfWidth } = film.sky;
  const width = Math.min(halfWidth, halfHeight * aspect);
  const core = front.clone().addScaledVector(right, shift * width).addScaledVector(up, -down).normalize();
  const tangent = right.addScaledVector(up, Math.tan(T.MathUtils.degToRad(tilt)));
  tangent.addScaledVector(core, -core.dot(tangent)).normalize();
  const north = new T.Vector3().crossVectors(tangent, core);
  return new T.Matrix3().set(
    tangent.x, tangent.y, tangent.z,
    north.x, north.y, north.z,
    core.x, core.y, core.z,
  );
}

export const panoramaGLSL = `
  uniform sampler2D sky;
  uniform mat3 galaxy;
  // Measure the pixel footprint on the unit sphere. UV derivatives jump by
  // one turn across the meridian and diverge at either pole, blurring stars
  // into radial streaks. The atlas already compensates for angular latitude.
  vec3 sphereLight(sampler2D image, vec3 p) {
    float radius = max(length(p.xz), 1e-7);
    float lon = radius > 1e-7 ? atan(p.x, p.z) : 0.;
    vec2 uv = .5 + vec2(lon * .159154943, atan(p.y, radius) * .318309886);
    float angle = max(length(dFdx(p)), length(dFdy(p)));
    float texels = angle * float(textureSize(image, 0).y) * .318309886;
    return textureLod(image, uv, log2(max(1., texels))).rgb;
  }
  vec3 starlight(vec3 direction) {
    return sphereLight(sky, normalize(galaxy * direction));
  }
`;
