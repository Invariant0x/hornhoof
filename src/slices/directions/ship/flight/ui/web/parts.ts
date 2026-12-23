import * as T from "three";
import crew from "./assets/models/crew.png";
import deck from "./assets/models/deck.png";
import exterior from "./assets/models/exterior.png";
import interior from "./assets/models/interior.png";

export const W = 1672,
  H = 941;
export const elevation = Math.asin(0.438);
const C = Math.cos(elevation),
  S = Math.sin(elevation);
export type Survey = [u: number, v: number, elevation: number];
export type Plan = [number, number];
export type Surface = keyof typeof images;
const images = { deck, interior, exterior, crew };

// Inverse orthographic survey. A point on the deck fixes its height;
// a wall uses the height above the projected foot of the same column.
export function point([u, v, h]: Survey) {
  return new T.Vector3(u - W / 2, h, (v - H / 2 + C * h) / S);
}
export function course(p: T.Vector3): Plan {
  return [p.x + W / 2, H / 2 + S * p.z - C * p.y];
}
export function group(p: T.Object3D, pos = new T.Vector3()) {
  const g = new T.Group();
  g.position.copy(pos);
  p.add(g);
  return g;
}

export function textures() {
  const l = new T.TextureLoader();
  const sources = new Map<Surface, T.MeshStandardMaterial>();
  const jobs: Promise<void>[] = [];
  for (const name of Object.keys(images) as Surface[]) {
    let complete: () => void, fail: () => void;
    jobs.push(
      new Promise((resolve, reject) => {
        complete = resolve;
        fail = reject;
      }),
    );
    const tex = l.load(
      images[name],
      () => complete(),
      undefined,
      () => fail(),
    );
    tex.colorSpace = T.SRGBColorSpace;
    tex.anisotropy = 4;
    // The broad bounce lighting is baked in the atlas. Dynamic light
    // affects the remaining diffuse lobe, normals and the metal response.
    sources.set(
      name,
      new T.MeshStandardMaterial({
        map: tex,
        emissiveMap: tex,
        emissive: 0xffffff,
        emissiveIntensity: 0.84,
        color: 0x666666,
        roughness: 0.72,
        metalness: 0.075,
        side: T.DoubleSide,
        toneMapped: false,
      }),
    );
  }
  const cavity = new T.MeshStandardMaterial({
    color: 0x201e20,
    roughness: 0.84,
    side: T.DoubleSide,
  });
  function model(
    parent: T.Group,
    geo: T.BufferGeometry,
    name: Surface,
    offset = new T.Vector3(),
  ) {
    const mesh = new T.Mesh(geo, sources.get(name)!);
    mesh.position.copy(offset);
    parent.add(mesh);
    return mesh;
  }
  // Bake the UV coordinates once in the assembly pose. After baking,
  // every piece rotates and translates in its own object space.
  function bake(root: T.Group) {
    root.updateWorldMatrix(true, true);
    const inverse = root.matrixWorld.clone().invert();
    root.traverse((o) => {
      if (!(o instanceof T.Mesh) || !o.material.map || !o.material.emissiveMap)
        return;
      const g = o.geometry as T.BufferGeometry,
        attr = g.getAttribute("position");
      const uv = new T.BufferAttribute(new Float32Array(attr.count * 2), 2);
      const mat = new T.Matrix4().multiplyMatrices(inverse, o.matrixWorld);
      const v = new T.Vector3();
      for (let i = 0; i < attr.count; i++) {
        const [u, y] = course(v.fromBufferAttribute(attr, i).applyMatrix4(mat));
        uv.setXY(i, u / W, 1 - y / H);
      }
      g.setAttribute("uv", uv);
    });
  }
  function face(
    p: T.Group,
    name: Surface,
    outline: Survey[],
    offset = new T.Vector3(),
  ) {
    const geo = new T.BufferGeometry();
    const planar = outline.map(([x, y]) => new T.Vector2(x, -y));
    geo.setFromPoints(outline.map((q) => point(q).sub(offset)));
    geo.setIndex(T.ShapeUtils.triangulateShape(planar, []).flat());
    geo.computeVertexNormals();
    return model(p, geo, name);
  }
  function quad(p: T.Group, name: Surface, outline: Survey[]) {
    const geo = new T.BufferGeometry().setFromPoints(outline.map(point));
    geo.setIndex([0, 1, 2, 0, 2, 3]);
    geo.computeVertexNormals();
    return model(p, geo, name);
  }
  function wall(p: T.Group, name: Surface, upper: Survey[], lower: Survey[]) {
    for (let i = 1; i < upper.length; i++)
      quad(p, name, [upper[i - 1]!, upper[i]!, lower[i]!, lower[i - 1]!]);
  }
  function slab(
    p: T.Group,
    name: Surface,
    xy: Plan[],
    top: number,
    bottom: number,
  ) {
    const cap: Survey[] = xy.map(([x, y]) => [x, y, top]);
    const base: Survey[] = xy.map(([x, y]) => [
      x,
      y + (top - bottom) * C,
      bottom,
    ]);
    face(p, name, cap);
    wall(p, name, [...cap, cap[0]!], [...base, base[0]!]);
    const under = face(p, name, base);
    under.material = cavity;
  }
  function solid(
    p: T.Group,
    name: Surface,
    geometry: T.BufferGeometry,
    pos: T.Vector3,
    axis: T.Vector3,
    offset = new T.Vector3(),
  ) {
    geometry.applyQuaternion(
      new T.Quaternion().setFromUnitVectors(
        new T.Vector3(0, 1, 0),
        axis.clone().normalize(),
      ),
    );
    geometry.translate(pos.x - offset.x, pos.y - offset.y, pos.z - offset.z);
    return model(p, geometry, name);
  }
  function tube(
    p: T.Group,
    name: Surface,
    a: Survey,
    b: Survey,
    r: number,
    end = r,
    offset = new T.Vector3(),
    n = 20,
  ) {
    const from = point(a),
      to = point(b);
    return solid(
      p,
      name,
      new T.CylinderGeometry(end, r, from.distanceTo(to), n),
      from.clone().lerp(to, 0.5),
      to.sub(from),
      offset,
    );
  }
  function oval(
    p: T.Group,
    name: Surface,
    at: Survey,
    rx: number,
    ry: number,
    rz: number,
    offset = new T.Vector3(),
  ) {
    const v = point(at).sub(offset);
    const geo = new T.SphereGeometry(1, 24, 16).scale(rx, ry, rz);
    return model(p, geo, name, v);
  }
  function shaft(
    p: T.Group,
    name: Surface,
    origin: T.Vector3,
    axis: T.Vector3,
    profile: Plan[],
  ) {
    const geo = new T.LatheGeometry(
      profile.map(([r, d]) => new T.Vector2(r, d)),
      64,
    );
    return solid(p, name, geo, origin, axis);
  }
  const g = document.createElement("canvas");
  g.width = g.height = 128;
  const c = g.getContext("2d")!,
    fill = c.createRadialGradient(64, 64, 0, 64, 64, 64);
  [1, 0.68, 0.22, 0.06, 0].forEach((a, i) =>
    fill.addColorStop(
      [0, 0.09, 0.27, 0.56, 1][i]!,
      "rgba(255,255,255," + a + ")",
    ),
  );
  c.fillStyle = fill;
  c.fillRect(0, 0, 128, 128);
  const glint = new T.CanvasTexture(g);
  function glow(
    p: T.Group,
    pos: T.Vector3,
    color: number,
    size: number,
    power: number,
  ) {
    const m = new T.SpriteMaterial({
      map: glint,
      color,
      opacity: power,
      transparent: true,
      depthWrite: false,
      blending: T.AdditiveBlending,
      toneMapped: false,
    });
    const s = new T.Sprite(m);
    s.position.copy(pos);
    s.scale.setScalar(size);
    p.add(s);
    return s;
  }
  return {
    slab,
    face,
    quad,
    wall,
    tube,
    shaft,
    oval,
    solid,
    glow,
    bake,
    cavity,
    ready: Promise.all(jobs),
  };
}
export type Parts = ReturnType<typeof textures>;
