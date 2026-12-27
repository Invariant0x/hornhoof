import * as T from "three";
import { PORT, SPAN } from "./departure";

// Pressurised passage along local +Z from the station to the ship.
// Profiles run (axial travel, radius), including a real internal bore.
function sleeve(profile: [number, number][], sides = 48) {
  // Circumscribe the prescribed clear circle, including mid-facet rays.
  const bore = PORT.bore / Math.cos(Math.PI / sides);
  const points = profile.map(([z, r]) => new T.Vector2(r === PORT.bore ? bore : r, z));
  points.push(points[0]!);
  return new T.LatheGeometry(points, sides).rotateX(Math.PI / 2);
}

function folds() {
  const profile: [number, number][] = [];
  for (let i = 0; i < 20; i++) {
    profile.push([i / 20, 1.083], [(i + .27) / 20, 1.145], [(i + .56) / 20, 1.145]);
  }
  profile.push([1, 1.083], [1, 1.057], [0, 1.057]);
  return sleeve(profile, 40);
}

function casing(parent: T.Group) {
  const steel = new T.MeshStandardMaterial({ color: 0x86908f, metalness: .86, roughness: .274 });
  const seal = new T.MeshStandardMaterial({ color: 0x202628, metalness: .14, roughness: .78 });
  const paint = new T.MeshStandardMaterial({ color: 0x88623f, metalness: .57, roughness: .51 });
  const nose = new T.Group();
  const base = new T.Mesh(sleeve([
    [0, 1.325], [.081, 1.325], [.118, 1.289], [.24, 1.271], [.258, 1.236],
    [.258, 1.063], [.23, PORT.bore], [0, PORT.bore],
  ]), steel);
  const bellows = new T.Mesh(folds(), seal);
  bellows.position.z = .245;
  parent.add(base, bellows, nose);
  parent.add(new T.Mesh(sleeve([[.128, 1.299], [.201, 1.29], [.201, 1.26], [.128, 1.26]]), paint));
  nose.add(
    new T.Mesh(sleeve([
      [-.342, 1.177], [-.318, 1.267], [-.235, 1.267], [-.215, 1.214], [-.168, 1.111],
      [-.039, 1.111], [-.039, PORT.bore], [-.342, PORT.bore],
    ]), steel),
    new T.Mesh(sleeve([[-.308, 1.272], [-.251, 1.272], [-.251, 1.249], [-.308, 1.249]]), paint),
    new T.Mesh(sleeve([[-.063, 1.114], [0, 1.114], [0, PORT.bore], [-.063, PORT.bore]]), seal),
  );
  const collars = new T.InstancedMesh(sleeve([
    [-.036, 1.159], [-.024, 1.183], [.024, 1.183], [.036, 1.159],
    [.036, 1.078], [-.036, 1.078],
  ]), steel, 4);
  parent.add(collars);
  return { nose, bellows, collars };
}

const matrix = new T.Matrix4();
const scale = new T.Vector3();
const tint = new T.Color();
function piece(
  batch: T.InstancedMesh, index: number, angle: number, r: number, z: number,
  width: number, height: number, depth: number, color: number,
) {
  matrix.makeRotationZ(angle).scale(scale.set(width, height, depth));
  matrix.setPosition(-Math.sin(angle) * r, Math.cos(angle) * r, z);
  batch.setMatrixAt(index, matrix);
  batch.setColorAt(index, tint.setHex(color));
}

function fittings(parent: T.Group, nose: T.Group) {
  const metal = new T.MeshStandardMaterial({ roughness: .42, metalness: .63 });
  const bulbs = new T.MeshBasicMaterial({ toneMapped: false });
  const box = new T.BoxGeometry();
  const shoe = new T.InstancedMesh(box, metal, 12);
  const lamps = new T.InstancedMesh(box, bulbs, 8);
  const heels = new T.InstancedMesh(box, metal, 8);
  const pockets = new T.InstancedMesh(box, metal, 8);
  const rods = new T.InstancedMesh(new T.CylinderGeometry(1, 1, 1, 10).rotateX(Math.PI / 2), metal, 24);
  parent.add(rods, heels);
  nose.add(shoe, lamps, pockets);
  for (let i = 0; i < 8; i++) {
    const a = Math.PI * i / 4;
    piece(heels, i, a, 1.264, .251, .137, .119, .216, 0x465566);
    piece(pockets, i, a, 1.225, -.344, .125, .128, .124, 0x2b343e);
    piece(lamps, i, a, 1.292, -.353, .091, .014, .041, i % 2 ? 0xc8e6e8 : 0xffcf91);
  }
  // Telescopic rods nest with a positive overlap even at maximum extension.
  // Radial fingers bear on the four solid corners outside the pressure bore.
  return (length: number, opened: number) => {
    for (let i = 0; i < 4; i++) {
      const a = i * Math.PI / 2;
      for (let j = 0; j < 6; j++) {
        const radius = .042 - .0041 * j;
        const z = .25 + .414 + j * (length - .828) / 5;
        piece(rods, 6 * i + j, a, 1.236, z, radius, radius, .828, j % 2 ? 0xb2bdc2 : 0x6a7782);
      }
      const p = a + Math.PI / 4;
      const r = 1.162 + .06 * opened;
      const d = -.105 * opened;
      piece(shoe, i * 3, p, r, d - .149, .148, .105, .291, 0x56616b);
      piece(shoe, i * 3 + 1, p, r, d - .037, .228, .135, .074, 0x303a41);
      piece(shoe, i * 3 + 2, p, r + .054, d - .139, .119, .016, .146, 0xa67e55);
    }
    for (const mesh of [rods, shoe]) {
      mesh.instanceMatrix.needsUpdate = true;
      mesh.boundingBox = mesh.boundingSphere = null;
    }
  };
}

export function gangway() {
  const root = new T.Group();
  root.name = "PortUmbilical";
  root.position.set(0, PORT.height, PORT.terminal);
  const { nose, bellows, collars } = casing(root);
  const close = fittings(root, nose);
  let previous = -1, latch = -1;
  function move(reach: number, opened: number) {
    if (reach === previous && opened === latch) return;
    previous = reach;
    latch = opened;
    nose.position.z = reach;
    const length = reach - .57;
    bellows.scale.z = length;
    for (let i = 0; i < 4; i++) {
      collars.setMatrixAt(i, matrix.makeTranslation(0, 0, .25 + length * (i + 1) / 5));
    }
    collars.instanceMatrix.needsUpdate = true;
    collars.boundingBox = collars.boundingSphere = null;
    close(length, opened);
  }
  move(SPAN, 0);
  return { root, move };
}
