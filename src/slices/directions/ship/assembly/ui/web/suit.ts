import { body, helmet, jetAngle, jetLength, jetPivot, limbs, tool, wrist } from "./pose";
import { tailor, type Finish } from "./tailor";

type Kit = ReturnType<typeof tailor>;
type Angles = [number, number, number];
const sides = [-1, 1];
const front: Angles = [Math.PI / 2, 0, 0];
const across: Angles = [0, 0, Math.PI / 2];

// Dye and finish. Ivory cloth, enamel, metals, coated glass and lamps react
// separately to the weld. The burnt orange stripe identifies the rigging crew.
const badge: Finish = [0x363942, -2];
const weave: Finish = [0xd8cfb9, -1];
const cloth: Finish = [0xd8cfb9, 0], welt: Finish = [0x968875, 0], canvas: Finish = [0x574c44, 0];
const shell: Finish = [0xf0e6d1, 1], seal: Finish = [0x292b34, 1], slate: Finish = [0x47505b, 1];
const orange: Finish = [0xe3682b, 1], rubber: Finish = [0x181c25, 0], palm: Finish = [0x413d3c, 0];
const alloy: Finish = [0x9b9daa, 2], brass: Finish = [0xe5a358, 2], bronze: Finish = [0x9b4926, 2];
const lens: Finish = [0x102237, 3], ice: Finish = [0x9beaff, 4], warm: Finish = [0xffda92, 4];
const nozzle: Finish = [0x273e4c, 5];

function head({ bind, surface, loft, band, panel, braid }: Kit) {
  bind(helmet);
  loft(shell, [0, 0, 0], [
    [-194, 88, 92, 0, 0.47], [-164, 151, 142, 5, 0.73], [-137, 177, 169], [-109, 197, 186],
    [-56, 212, 208], [9, 218, 216], [70, 209, 205], [101, 196, 191], [128, 179, 174],
    [149, 160, 157], [167, 139, 137], [182, 113, 111], [194, 83, 83], [204, 38, 38], [206, 5, 5],
  ], 36, 0.93);

  // A broad, curved faceplate. Each nested ring follows the same shell
  // equation so the lens, plated edge and dark gaskets meet without gaps.
  function shield(m: Finish, rings: [number, number][]) {
    surface(m, [0, -9, 0], [0, 0, 0], rings.length, 44, (i, _j, a, v) => {
      const [r, lift] = rings[i]!;
      const x = r * Math.cos(a), y = r * Math.sin(a);
      const u = Math.sign(x) * Math.abs(x) ** 0.785;
      const w = Math.sign(y) * Math.abs(y) ** 0.785;
      v.set(196 * u, 132 * w, 262 + lift - 115 * u * u - 59 * w * w);
      return 1;
    }, false);
  }
  shield(seal, [[1.14, -44], [1.14, -13], [1.115, 1], [1.08, 6], [1.04, 3]]);
  shield(brass, [[1.074, 4], [1.055, 9], [1.014, 9], [1.004, 1]]);
  shield(rubber, [[1.012, 3], [0.985, 5], [0.969, 0]]);
  shield(lens, Array.from({ length: 13 }, (_, i) => [0.98 * (1 - i / 12), 0]));

  // Work-light bridge, brow and rear communications grille.
  panel(seal, [0, 145, 135], 187, 59, 68, 20, [-0.32, 0, 0]);
  panel(slate, [0, 151, 161], 167, 48, 28, 13, [-0.26, 0, 0]);
  panel(rubber, [0, 149, 175], 132, 29, 10, 9);
  for (const x of [-42, 0, 42]) panel(warm, [x, 149, 181], 34, 15, 5, 5);
  panel(seal, [0, 56, -200], 154, 83, 31, 18, [-0.28, 0, 0]);
  panel(slate, [0, 55, -215], 132, 63, 13, 12, [-0.28, 0, 0]);
  panel(warm, [0, 66, -220], 79, 8, 10, 3);
  for (const y of [30, 43]) panel(rubber, [0, y, -232 + y * 0.19], 95, 6, 7, 2);
  for (const s of sides) {
    // Raised longitudinal seams on the split hard shell.
    braid(slate, [
      [s * 60, 65, -201], [s * 60, 128, -166], [s * 60, 167, -126], [s * 60, 194, -59],
      [s * 60, 200, 0], [s * 60, 194, 59], [s * 60, 167, 126], [s * 60, 128, 166],
    ], 5, 24, 6);
    band(seal, [s * 203, -19, 35], 83, 41, 83, across, 24);
    band(alloy, [s * 225, -19, 35], 68, 11, 68, across, 24);
    band(slate, [s * 233, -19, 35], 60, 10, 60, across, 24);
    band(brass, [s * 240, -19, 35], 39, 8, 39, across);
    band(seal, [s * 246, -19, 35], 27, 10, 27, across, 8);
    for (const k of [-1, 1]) band(alloy, [s * 240, -19 + k * 49, 35], 6, 5, 6, across, 6);
    panel(seal, [s * 197, -21, -76], 45, 74, 27, 10, [0, -s * 1.13, 0]);
    for (const y of [-35, -19, -3]) panel(alloy, [s * 210, y, -83], 32, 5, 4, 2, [0, -s * 1.13, 0]);
  }
}

function jacket({ bind, loft, panel, band, braid }: Kit) {
  bind(body);
  loft(cloth, [0, 0, 0], [
    [-292, 119, 91, 0, 0.5], [-259, 187, 126, 0, 0.72], [-209, 208, 145],
    [-132, 195, 152], [-100, 192, 150, 0, 0.61], [-82, 204, 153], [-39, 211, 167],
    [22, 225, 172], [131, 238, 173], [186, 223, 161], [232, 161, 142, 0, 0.55],
  ], 20, 0.76, [0, 0, 0], 3);
  loft(seal, [0, 0, 21], [[202, 166, 154], [216, 200, 182], [250, 193, 187], [284, 160, 161]], 24);
  band(alloy, [0, 242, 22], 202, 17, 192, undefined, 24);
  band(orange, [0, 259, 22], 199, 21, 188, undefined, 24);
  band(rubber, [0, 275, 22], 184, 14, 176, undefined, 24);

  // Regulator, pressure gauge and paired harness straps running into the belt.
  panel(seal, [0, 88, 172], 231, 174, 75, 25);
  panel(shell, [0, 92, 206], 216, 144, 34, 21);
  panel(slate, [0, 98, 225], 182, 89, 18, 13);
  panel(rubber, [-27, 99, 235], 95, 60, 7, 8);
  for (const x of [-58, -43, -28, -13, 2]) panel(ice, [x, 100, 240], 10, 33, 4, 3);
  band(brass, [51, 99, 237], 27, 11, 27, front);
  band(seal, [51, 99, 245], 19, 8, 19, front, 10);
  panel(warm, [53, 105, 250], 5, 15, 3, 1, [0, 0, -0.37]);
  for (const x of [-47, 0, 47]) panel(seal, [x, 38, 223], 36, 9, 8, 3);
  loft(canvas, [0, -145, 0], [[-40, 202, 154], [-33, 213, 162], [36, 213, 162], [42, 202, 154]], 20, 0.65);
  panel(seal, [0, -145, 157], 138, 84, 38, 14);
  panel(brass, [0, -145, 179], 109, 60, 12, 9);
  panel(canvas, [0, -145, 185], 68, 25, 7, 4);
  for (const s of sides) {
    panel(canvas, [s * 152, 52, 141], 51, 310, 32, 12, [0, s * 0.33, -s * 0.124]);
    panel(bronze, [s * 153, 46, 158], 26, 276, 10, 6, [0, s * 0.33, -s * 0.124]);
    panel(seal, [s * 163, 143, 164], 68, 68, 26, 10, [0, s * 0.33, -s * 0.124]);
    panel(alloy, [s * 167, 143, 179], 51, 32, 12, 6, [0, s * 0.33, -s * 0.124]);
    panel(canvas, [s * 177, -150, 104], 106, 97, 66, 15, [0, s * 0.54, 0]);
    panel(welt, [s * 191, -136, 130], 97, 52, 26, 10, [0, s * 0.54, 0]);
    panel(seal, [s * 202, -150, 147], 24, 30, 13, 5, [0, s * 0.54, 0]);
    braid(seal, [[s * 70, 12, 195], [s * 77, -40, 199], [s * 105, -77, 170], [s * 111, -130, 145]], 15);
    band(alloy, [s * 70, 3, 196], 22, 19);
    band(brass, [s * 110, -95, 157], 20, 17);
  }
}

function pack({ panel, band, loft, braid }: Kit) {
  panel(rubber, [0, 44, -173], 375, 451, 106, 39);
  panel(slate, [0, 46, -263], 396, 501, 155, 46);
  panel(seal, [0, 64, -348], 330, 438, 56, 30);
  panel(shell, [0, 100, -371], 302, 331, 56, 31);
  panel(orange, [0, 190, -402], 290, 54, 10, 6);
  panel(seal, [0, 189, -409], 94, 25, 6, 5);
  for (const x of [-26, 0, 26]) panel(warm, [x, 189, -413], 15, 10, 3, 2);
  panel(slate, [0, 60, -401], 215, 123, 17, 19);
  panel(rubber, [0, 60, -410], 187, 101, 9, 11);
  for (let i = 0; i < 5; i++) panel(alloy, [0, 21 + i * 19, -418], 169, 9, 16, 3, [-0.45, 0, 0]);
  panel(canvas, [0, -108, -365], 255, 82, 67, 12);
  for (const x of [-78, 0, 78]) {
    band(slate, [x, -109, -399], 31, 18, 31, front, 12);
    band(brass, [x, -109, -410], 23, 8, 23, front, 10);
    band(rubber, [x, -109, -415], 15, 6, 15, front, 8);
  }
  braid(alloy, [[-92, 252, -371], [-87, 295, -371], [0, 299, -371], [87, 295, -371], [92, 252, -371]], 12);
  const h = jetLength * 1000;
  for (const s of sides) {
    panel(seal, [s * 112, 10, -376], 34, 129, 49, 6);
    panel(brass, [s * 112, -16, -403], 21, 39, 11, 4);
    panel(alloy, [s * 165, 53, -327], 24, 404, 67, 11);
    // Pressure vessels, clamps and small reverse-thrust ports.
    const x = jetPivot(s).x * 1000;
    loft(shell, [x, 0, -263], [
      [-145, 35], [-126, 55], [-85, 58], [-67, 67], [169, 67], [210, 62], [241, 41], [249, 24],
    ]);
    for (const y of [-55, 139]) {
      band(seal, [x, y, -263], 73, 45);
      band(orange, [x, y, -263], 74, 22);
      panel(alloy, [x + s * 73, y, -263], 12, 31, 33, 4);
    }
    band(slate, [x, 247, -263], 36, 30);
    band(alloy, [x, 265, -263], 28, 12);
    band(rubber, [x, 272, -263], 18, 6);
    panel(seal, [x, -135, -263], 122, 100, 121, 19);
    band(alloy, [x, -123, -325], 39, 22, 39, front);
    band(rubber, [x, -123, -338], 25, 8, 25, front);
    band(nozzle, [x, -123, -344], 17, 6, 17, front);
    loft(bronze, [x, -168, -263], [[-h, 53], [-h + 12, 54], [-39, 37], [-21, 36], [0, 48]], 20, 1, [jetAngle, 0, 0]);
    const bell = (r: number, y: number, m: Finish, height: number) =>
      band(m, [x, -168 - Math.cos(jetAngle) * y, -263 - Math.sin(jetAngle) * y], r, height, r, [jetAngle, 0, 0], 20);
    bell(56, h - 5, alloy, 12);
    bell(46, h, rubber, 7);
    bell(37, h + 4, nozzle, 5);
    bell(26, h + 7, ice, 2);
  }
  band(brass, [261, -106, -214], 25, 44, 25, across, 10);
}

function arm({ bind, loft, band, panel }: Kit, { side: s, upper, fore }: (typeof limbs)[number]) {
  bind(upper);
  loft(weave, [0, 0, 0], [
    [-311, 60, 61, 0, 0.5], [-302, 74], [-286, 83], [-263, 77, 74, 0, 0.63], [-240, 86],
    [-218, 83], [-197, 88], [-158, 87], [-114, 90], [-86, 92], [-49, 98], [10, 102], [63, 83], [92, 37],
  ], 16, 1, [0, 0, 0], 3.3);
  loft(shell, [0, 0, 0], [[-66, 105], [-56, 111], [9, 112], [53, 100], [87, 71], [105, 25]], 16);
  band(slate, [0, -68, 0], 106, 14);
  band(orange, [0, -110, 0], 101, 44);
  band(brass, [0, -136, 0], 98, 11);
  band(welt, [0, -166, 0], 95, 10);

  const outer: Angles = [0, s * Math.PI / 2, 0];
  panel(badge, [s * 108, -8, 0], 89, 84, 14, 18, outer);
  band(seal, [0, -305, 0], 86, 24);
  loft(rubber, [0, -346, 0], [[-61, 53], [-40, 75], [-18, 84], [9, 83], [41, 79], [67, 53]]);
  band(slate, [s * 73, -346, 0], 55, 28, 55, across, 12);
  band(alloy, [s * 87, -346, 0], 31, 9, 31, across, 10);
  band(seal, [s * 93, -346, 0], 18, 8, 18, across, 6);

  bind(fore);
  loft(weave, [0, 0, 0], [
    [-273, 58, 60, 0, 0.52], [-250, 66], [-205, 70], [-193, 78], [-160, 83],
    [-144, 82], [-133, 76, 77, 0, 0.64], [-116, 85], [-105, 82], [-92, 77, 77, 0, 0.6],
    [-77, 84], [-54, 73], [-31, 67, 64, 0, 0.48],
  ], 16, 0.9, [0, 0, 0], 2.6);
  band(welt, [0, -57, 0], 82, 11);
  band(seal, [0, -240, 0], 80, 55);
  band(alloy, [0, -226, 0], 84, 23);
  band(brass, [0, -250, 0], 82, 15);
  band(rubber, [0, -284, 0], 70, 52);
  band(slate, [0, -305, 0], 67, 18);
  loft(palm, [0, -319, 0], [[-53, 39], [-25, 56], [0, 63], [26, 61]]);
  if (s < 0) {
    panel(seal, [0, -175, 78], 110, 136, 38, 15);
    panel(alloy, [0, -174, 97], 95, 119, 9, 11);
    panel(rubber, [0, -171, 102], 80, 96, 5, 8);
    for (let i = 0; i < 4; i++) {
      panel(i === 3 ? warm : ice, [-i * 4, -141 - i * 20, 106], 58 - i * 8, 9, 3, 2);
    }
  } else {
    panel(shell, [0, -171, 74], 103, 89, 20, 18);
    panel(orange, [0, -175, 86], 69, 15, 6, 4);
  }
}

function leg({ bind, loft, band, panel, braid }: Kit, { side: s, thigh, shin, boot }: (typeof limbs)[number]) {
  bind(thigh);
  loft(weave, [0, 0, 0], [
    [-324, 66, 64, 0, 0.51], [-316, 85], [-299, 90], [-277, 94, 96, 0, 0.69],
    [-248, 94, 96], [-193, 105, 111], [-109, 99, 106], [-76, 99, 108], [-33, 102, 111, 0, 0.64], [1, 89, 102],
  ], 16, 0.96, [0, 0, 0], 3.2);
  band(welt, [0, -91, 0], 110, 31, 119);
  band(canvas, [0, -241, 0], 106, 28, 110);
  band(seal, [0, -316, 0], 98, 18);

  const side: Angles = [0, s * Math.PI / 2, 0];
  panel(welt, [s * 103, -164, 0], 140, 167, 56, 20, side);
  panel(cloth, [s * 128, -142, 0], 135, 85, 22, 18, side);
  panel(canvas, [s * 141, -165, 0], 44, 51, 10, 6, side);
  panel(brass, [s * 146, -161, 0], 35, 19, 6, 4, side);

  bind(shin);
  loft(rubber, [0, 0, 0], [[-87, 65], [-47, 91], [0, 96], [46, 83], [81, 51]]);
  panel(slate, [0, 0, 76], 167, 161, 79, 42, [-0.43, 0, 0]);
  panel(seal, [0, 14, 106], 129, 105, 32, 27, [-0.43, 0, 0]);
  panel(alloy, [0, 45, 114], 84, 12, 12, 4, [-0.43, 0, 0]);
  loft(weave, [0, 0, 0], [
    [-315, 77], [-267, 87], [-255, 81, 80, 0, 0.54], [-226, 92], [-203, 88],
    [-153, 90, 93], [-102, 92, 96], [-81, 94], [-49, 84, 86, 0, 0.6],
  ], 16, 0.93, [0, 0, 0], 3);
  band(canvas, [0, -96, 0], 102, 25, 108);
  band(orange, [0, -132, 0], 102, 48, 109);
  band(welt, [0, -165, 0], 98, 10, 102);
  band(slate, [0, -285, 0], 94, 28);
  band(brass, [0, -303, 0], 92, 14);
  band(seal, [0, -330, 0], 87, 47);

  bind(boot);
  loft(seal, [0, 0, 0], [
    [-84, 89, 122, 36], [-58, 86, 123, 37], [-25, 83, 113, 37], [-4, 87, 92, 14], [28, 81, 75],
  ], 16, 0.68);
  loft(seal, [0, -53, 122], [[-32, 90, 82], [-15, 94, 85], [9, 93, 84], [27, 87, 78], [35, 72, 62]], 16, 0.59);
  panel(slate, [0, -39, 199], 108, 19, 18, 7);
  braid(slate, [[-78, -37, 68], [-64, 0, 79], [0, 9, 97], [64, 0, 79], [78, -37, 68]], 14, 8, 8);
  panel(brass, [0, 13, 99], 61, 22, 28, 5, [0.24, 0, 0]);
  panel(slate, [s * 88, -47, 4], 94, 42, 13, 11, side);
  panel(orange, [s * 96, -47, 4], 58, 13, 7, 4, side);
  panel(rubber, [0, -95, 59], 200, 308, 46, 41, front);
  panel(welt, [0, -81, 59], 201, 308, 12, 39, front);
  for (let i = 0; i < 6; i++) {
    panel(slate, [0, -119, -57 + i * 45], 160, 20, 20, 7, front);
  }
}

function equipment({ bind, band, loft, panel, braid }: Kit) {
  bind(tool);
  loft(alloy, [0, 0, 0], [[8, 8], [29, 12], [42, 14], [67, 18], [73, 21]], 12);
  band(brass, [0, 74, 0], 26, 37);
  band(seal, [0, 104, 0], 36, 48);
  for (const y of [89, 102, 115]) band(alloy, [0, y, 0], 41, 7);
  band(orange, [0, 172, 0], 44, 97);
  band(slate, [0, 252, 0], 47, 81);
  band(brass, [0, 220, 0], 51, 17);
  band(alloy, [54, 189, -7], 19, 32, 19, across, 12);
  panel(seal, [0, 312, 0], 107, 112, 99, 23);
  panel(orange, [0, 317, 48], 88, 91, 17, 16);
  panel(rubber, [0, 317, 58], 65, 36, 6, 8);
  panel(ice, [0, 317, 63], 43, 9, 5, 3);
  band(alloy, [0, 311, 0], 24, 405, 24, across, 12);
  for (const s of sides) {
    band(rubber, [s * 122, 311, 0], 30, 137, 30, across, 12);
    band(brass, [s * 199, 311, 0], 39, 15, 39, across, 12);
    const x = 1000 * wrist(s).x - s * 14;
    panel(palm, [x, 345, -34], 119, 94, 91, 31);
    panel(slate, [x, 380, -21], 112, 39, 74, 14);
    for (let i = 0; i < 4; i++) {
      const u = s * (86 + i * 29);
      const reach = i === 3 ? 8 : 0;
      braid(palm, [[u, 351, -21], [u, 356, 23], [u, 333, 43], [u, 294 + reach, 39], [u, 277 + reach, 16]], 15, 7, 7);
      panel(i === 0 ? orange : welt, [u, 331, 54], 22, 22, 13, 5);
    }
    braid(palm, [[s * 113, 342, -52], [s * 78, 308, -37], [s * 85, 277, -15], [s * 103, 270, 4]], 21, 7, 8);
  }
}

export function suitGeometry() {
  const kit = tailor();
  head(kit);
  jacket(kit);
  pack(kit);
  for (const limb of limbs) {
    arm(kit, limb);
    leg(kit, limb);
  }
  equipment(kit);
  return kit.build(bronze);
}
