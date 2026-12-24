import * as T from "three";
import { GLTFLoader, type GLTF } from "three/addons/loaders/GLTFLoader.js";
import { afterEach, expect, test, vi } from "vitest";
import { sampleCosmos } from "../../ui/web/bridge/cosmos/field";
import { galaxyBasis } from "../../ui/web/bridge/cosmos/panorama";
import { layout } from "../../ui/web/bridge/hull/profile";
import { pilotCabin } from "../../ui/web/bridge/pilot/cabin";
import { batchSurfaces } from "../../ui/web/bridge/pilot/coatings";
import { film } from "../../ui/web/bridge/pilot/film";
import { berthModel } from "../../ui/web/bridge/pilot/terminal";
import { resolvePlan } from "../../ui/web/bridge/plan";
import { bearing, ISO } from "../../ui/web/bridge/space";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("the galactic centre is to the right and below the hull, with the star lane rising right", () => {
  const front = bearing(ISO.angle, ISO.tilt).negate();
  const right = new T.Vector3().crossVectors(front, new T.Vector3(0, 1, 0)).normalize();
  const up = new T.Vector3().crossVectors(right, front);
  for (const aspect of [1320 / 750, 390 / 844]) {
    const inverse = galaxyBasis(front, aspect).transpose();
    const height = Math.min(film.sky.halfHeight, film.sky.halfWidth / aspect);
    const project = (u: number, v: number) => {
      const a = (u - .5) * Math.PI * 2;
      const b = (v - .5) * Math.PI;
      const dir = new T.Vector3(Math.sin(a) * Math.cos(b), Math.sin(b), Math.cos(a) * Math.cos(b));
      dir.applyMatrix3(inverse);
      const depth = dir.dot(front);
      return [dir.dot(right) / (height * depth * aspect), dir.dot(up) / (height * depth)] as const;
    };
    const [x, y] = project(.496, .482);
    expect(x).toBeGreaterThan(.5);
    expect(x).toBeLessThan(.88);
    expect(y).toBeLessThan(-.15);
    expect(y).toBeGreaterThan(-.6);
    expect(project(.52, .5)[1]).toBeGreaterThan(project(.48, .5)[1]);
  }
  expect(sampleCosmos(0).planets).toEqual([]);
  expect(sampleCosmos(1_650).planets[0]?.opacity).toBe(0);
  expect(sampleCosmos(5_000).planets[0]?.opacity).toBe(1);
});

function hull() {
  const root = new T.Group();
  for (const name of ["Roof", "Keepsakes", "Floor", "PortWall"]) {
    const group = new T.Group();
    group.name = group.userData.assembly = name;
    const mat = new T.MeshStandardMaterial({ color: 0x8b8975, metalness: .68, roughness: .51 });
    mat.name = name === "Floor" ? "hull_deck_oc" : "steel_oc";
    mat.userData.finish = "metal";
    group.add(new T.Mesh(new T.BoxGeometry(), mat));
    root.add(group);
  }
  return root;
}

test("the 01 sky probe and cut shadows survive a preview round trip without per-frame rebaking", () => {
  vi.stubGlobal("innerWidth", 1280);
  const target = new T.WebGLCubeRenderTarget(16);
  const exposed = vi.spyOn(T.PMREMGenerator.prototype, "fromScene").mockReturnValue(target);
  const release = vi.spyOn(target, "dispose");
  const sample = hull();
  vi.spyOn(GLTFLoader.prototype, "load").mockImplementation((_url, done) => {
    done({ scene: sample } as GLTF);
  });
  const renderer = {
    shadowMap: { enabled: false, needsUpdate: false }, capabilities: { maxTextureSize: 4096 },
  } as T.WebGLRenderer;
  const sky = new T.Texture();
  const maps = { texture: sky, basis: new T.Matrix3() };
  const cabin = pilotCabin(new T.Group(), new T.Texture(), renderer, maps, vi.fn(), vi.fn());
  cabin.request();
  expect(cabin.available).toBe(true);
  expect(exposed).not.toHaveBeenCalled();
  const layout01 = layout(resolvePlan(1));
  cabin.mount(layout01, true);
  expect(cabin.berth?.reflection).toBe(target.texture);
  expect(renderer.shadowMap.enabled).toBe(true);
  const deck = sample.getObjectByName("Floor")!.children[0] as T.Mesh<T.BufferGeometry, T.MeshStandardMaterial>;
  expect(deck.geometry.getAttribute("coating").getW(0)).toBe(1);
  expect(deck.customDepthMaterial).toBeInstanceOf(T.MeshDepthMaterial);
  const camera = new T.PerspectiveCamera();
  camera.position.set(-12, 17, 26);
  cabin.update(camera, 1, false, 0);
  renderer.shadowMap.needsUpdate = false;
  for (let i = 0; i < 40; i++) cabin.update(camera, 1, false, 0);
  expect(renderer.shadowMap.needsUpdate).toBe(false);
  cabin.update(camera, 0, false, 0);
  expect(renderer.shadowMap.needsUpdate).toBe(true);
  cabin.mount(layout(resolvePlan(4)), false);
  expect(sample.visible).toBe(false);
  expect(renderer.toneMapping).toBe(T.NoToneMapping);
  expect(renderer.shadowMap.enabled).toBe(false);
  cabin.mount(layout01, true);
  expect(sample.visible).toBe(true);
  expect(renderer.toneMapping).toBe(T.AgXToneMapping);
  expect(exposed).toHaveBeenCalledOnce();
  cabin.dispose();
  expect(release).toHaveBeenCalledOnce();
  expect(deck.material.envMap).toBeNull();
});

test("a real lens guides the moving pool of light while the exposure of other materials stays independent", () => {
  const asset = new T.Group();
  const pane = new T.MeshStandardMaterial({ transparent: true, opacity: .15 });
  asset.add(new T.Mesh(new T.PlaneGeometry(), pane));
  const terminal = berthModel(asset);
  const camera = new T.PerspectiveCamera();
  const home = new T.Vector3(4.2045, 0, 2.37);
  camera.position.set(-12, 16, 21);
  terminal.update(camera, home, 0);
  const search = terminal.root.children.find(n => n instanceof T.SpotLight) as T.SpotLight;
  const mark = search.target.position.clone();
  expect(pane.depthWrite).toBe(false);
  terminal.update(camera, home, 1);
  expect(search.target.position.distanceTo(mark)).toBeGreaterThan(.25);
  terminal.update(camera, home, 7.2);
  expect(search.intensity).toBe(0);
  expect(terminal.root.visible).toBe(false);
});

test("joining panels preserves both UV sets and the tangent convention of the baked relief", () => {
  const ship = new T.Group();
  const surfaces = new T.Group();
  ship.add(surfaces);
  const sheet = new T.Texture();
  const contact = new T.Texture();
  const relief = new T.Texture();
  contact.channel = relief.channel = 1;
  const makePanel = () => {
    const geo = new T.PlaneGeometry(1, 1);
    geo.setAttribute("uv1", geo.getAttribute("uv").clone());
    const mat = new T.MeshStandardMaterial({ normalMap: relief, aoMap: contact });
    mat.normalScale.set(.6, -.6);
    return new T.Mesh(geo, mat);
  };
  const first = makePanel();
  surfaces.add(first, makePanel());
  batchSurfaces(ship, sheet);
  expect(surfaces.children).toEqual([first]);
  expect(first.geometry.getAttribute("uv1").count).toBe(8);
  expect(first.material.normalMap).toBe(relief);
  expect(first.material.normalScale.toArray()).toEqual([.6, -.6]);
  expect(first.material.aoMap).toBe(contact);
  expect(first.material.roughnessMap).toBe(sheet);
  expect(sheet.channel).toBe(0);
});

test("closed fittings cull their inner faces, but a real section still shows both sides", () => {
  const cabin = new T.Group();
  const normalMap = new T.Texture();
  const aoMap = new T.Texture();
  function fitting(assembly: string) {
    const part = new T.Group();
    part.userData.assembly = assembly;
    const mesh = new T.Mesh(new T.BoxGeometry(), new T.MeshStandardMaterial({ normalMap, aoMap }));
    part.add(mesh);
    cabin.add(part);
    return mesh;
  }
  const left = fitting("EngineL");
  const right = fitting("EngineR");
  const wall = fitting("PortWall");
  const cabinet = fitting("Service");
  const hatch = fitting("HatchR");
  batchSurfaces(cabin, new T.Texture());
  expect(left.material.side).toBe(T.FrontSide);
  expect(left.material.shadowSide).toBe(T.DoubleSide);
  expect(right.material).toBe(left.material);
  expect(wall.material.side).toBe(T.DoubleSide);
  expect(cabinet.material).toBe(wall.material);
  expect(hatch.material).toBe(wall.material);
  expect(cabin.children).toHaveLength(5);
  expect(left.material.normalMap).toBe(wall.material.normalMap);
  expect(left.material.aoMap).toBe(wall.material.aoMap);
});
