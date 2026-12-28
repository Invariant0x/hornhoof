import * as T from "three";
import { group, point, type Parts, type Survey, type Plan } from "./parts";
export function interior(parent: T.Group, t: Parts) {
  const p = group(parent);
  // Deck, diagonal rear bulkhead and angled panoramic windscreen.
  t.slab(
    p,
    "deck",
    [
      [238, 520],
      [1128, 284],
      [1440, 365],
      [1444, 440],
      [448, 712],
      [276, 628],
    ],
    0,
    -65,
  );
  const rail: Survey[] = [
    [209, 414, 149],
    [309, 303, 289],
    [555, 233, 300],
    [615, 225, 293],
    [785, 166, 311],
    [948, 133, 313],
    [984, 130, 307],
    [1168, 109, 281],
    [1220, 131, 249],
  ];
  const foot: Survey[] = [
    [290, 563, 0],
    [351, 575, 0],
    [562, 516, 0],
    [620, 502, 0],
    [790, 457, 0],
    [948, 416, 0],
    [987, 410, 0],
    [1167, 365, 0],
    [1217, 356, 0],
  ];
  t.wall(p, "deck", rail, foot);
  t.wall(
    p,
    "deck",
    [
      [1152, 115, 284],
      [1276, 105, 277],
      [1484, 239, 190],
      [1517, 271, 174],
    ],
    [
      [1152, 355, 0],
      [1220, 347, 0],
      [1406, 419, 0],
      [1431, 427, 0],
    ],
  );
  // Bevel on the roof beam, reinforcement columns and galley.
  t.face(p, "deck", [
    [197, 421, 157],
    [308, 301, 290],
    [549, 252, 269],
    [555, 232, 295],
    [606, 230, 290],
    [626, 218, 301],
    [750, 196, 293],
    [781, 166, 314],
    [945, 132, 318],
    [979, 130, 313],
    [1001, 136, 301],
    [1168, 109, 292],
    [1191, 120, 285],
    [1275, 105, 281],
    [1304, 115, 269],
    [1194, 145, 255],
    [789, 205, 281],
    [629, 255, 280],
    [340, 326, 282],
    [280, 440, 165],
  ]);
  for (const [x, y, h] of [
    [359, 323, 284],
    [611, 281, 264],
    [728, 290, 220],
    [1008, 221, 228],
    [1166, 180, 212],
  ] as const) {
    t.slab(
      p,
      "deck",
      [
        [x - 8, y],
        [x + 2, y - 5],
        [x + 14, y],
        [x + 6, y + 5],
      ],
      h,
      0,
    );
  }
  t.tube(p, "deck", [730, 208, 288], [730, 174, 326], 5.4);
  t.tube(p, "deck", [444, 274, 290], [444, 267, 298], 8);
  t.slab(
    p,
    "deck",
    [
      [616, 316],
      [698, 298],
      [721, 309],
      [719, 328],
      [625, 346],
    ],
    212,
    0,
  );
  for (const dy of [0, 101]) {
    const y = dy ? 38 : 153;
    t.slab(
      p,
      "deck",
      [
        [363, 404 + dy],
        [560, 378 + dy],
        [599, 402 + dy],
        [376, 449 + dy],
      ],
      y,
      y - 20,
    );
    t.slab(
      p,
      "deck",
      [
        [361, 447 + dy],
        [596, 399 + dy],
        [605, 406 + dy],
        [367, 462 + dy],
      ],
      y - 17,
      y - 31,
    );
  }
  for (const i of [0, 1])
    t.tube(
      p,
      "deck",
      [365, 451 + i * 103, 139 - i * 110],
      [606, 404 + i * 103, 139 - i * 110],
      4,
    );
  t.slab(
    p,
    "deck",
    [
      [725, 363],
      [951, 311],
      [1000, 340],
      [750, 398],
    ],
    104,
    0,
  );
  t.slab(
    p,
    "deck",
    [
      [745, 307],
      [902, 274],
      [976, 280],
      [776, 326],
    ],
    184,
    174,
  );
  for (const [x, y] of [
    [855, 341],
    [917, 330],
    [880, 286],
    [899, 280],
    [921, 278],
    [943, 273],
  ] as const) {
    const h = x === 855 || x === 917 ? 114 : 180;
    t.tube(p, "deck", [x, y + 10, h], [x, y - 13, h + 25], 10);
  }
  t.oval(p, "deck", [917, 336, 121], 15, 14, 13);
  // Floor access pit, loose panel, cargo, electrical cable.
  t.slab(
    p,
    "interior",
    [
      [617, 554],
      [731, 520],
      [810, 563],
      [698, 608],
    ],
    4,
    -2,
  );
  t.slab(
    p,
    "interior",
    [
      [719, 578],
      [811, 557],
      [871, 590],
      [773, 615],
    ],
    12,
    1,
  );
  t.slab(
    p,
    "interior",
    [
      [440, 618],
      [496, 601],
      [533, 624],
      [474, 643],
    ],
    62,
    0,
  );
  t.slab(
    p,
    "interior",
    [
      [395, 520],
      [446, 512],
      [469, 527],
      [411, 542],
    ],
    57,
    0,
  );
  const cable = new T.MeshStandardMaterial({
    color: 0x302820,
    roughness: 0.59,
  });
  for (let i = 0; i < 4; i++) {
    const coil = new T.Mesh(new T.TorusGeometry(31 + i * 4.5, 3, 8, 45), cable);
    coil.rotation.x = Math.PI / 2;
    coil.position.copy(point([579, 645 - i, 6 + i]));
    p.add(coil);
  }
  // Local light occlusion falls off in deck space, independent of camera angle.
  const lightmap = document.createElement("canvas");
  lightmap.width = lightmap.height = 128;
  const c = lightmap.getContext("2d")!,
    ramp = c.createRadialGradient(64, 64, 7, 64, 64, 64);
  ramp.addColorStop(0, "#000e");
  ramp.addColorStop(0.6, "#0009");
  ramp.addColorStop(1, "#0000");
  c.fillStyle = ramp;
  c.fillRect(0, 0, 128, 128);
  const map = new T.CanvasTexture(lightmap);
  for (const [x, v, width, depth, a] of [
    [980, 512, 337, 304, 0.93],
    [611, 604, 214, 140, 0.8],
    [442, 675, 134, 87, 0.9],
    [1215, 406, 331, 128, 0.74],
    [580, 650, 123, 101, 0.62],
  ] as const) {
    const shadow = new T.Mesh(
      new T.PlaneGeometry(width, depth),
      new T.MeshBasicMaterial({
        map,
        transparent: true,
        depthWrite: false,
        opacity: a,
      }),
    );
    shadow.position.copy(point([x, v, 1.3]));
    shadow.rotation.order = "YXZ";
    shadow.rotation.x = -Math.PI / 2;
    shadow.rotation.y = 0.51;
    p.add(shadow);
  }
  // The worktable is built as separate top, metal legs, stool, cups and flask.
  const desk: Plan[] = [
    [865, 433],
    [1014, 395],
    [1079, 425],
    [925, 462],
  ];
  for (const [x, y] of desk) {
    t.slab(
      p,
      "interior",
      [
        [x - 4, y],
        [x + 3, y - 2],
        [x + 8, y + 1],
        [x - 1, y + 4],
      ],
      94,
      0,
    );
  }
  t.slab(
    p,
    "interior",
    [
      [880, 445],
      [919, 464],
      [919, 470],
      [875, 452],
    ],
    91,
    5,
  );
  t.slab(p, "interior", desk, 104, 94);
  t.slab(
    p,
    "interior",
    [
      [963, 486],
      [1007, 473],
      [1039, 485],
      [986, 500],
    ],
    52,
    40,
  );
  for (const [x, y] of [
    [972, 489],
    [991, 496],
    [1030, 487],
  ] as const)
    t.tube(p, "interior", [x, y, 50], [x, y + 41, 4], 4);
  for (const [x, y] of [
    [916, 437],
    [933, 444],
    [981, 421],
  ] as const)
    t.tube(p, "interior", [x, y, 106], [x, y - 16, 124], 8);
  t.tube(p, "interior", [965, 434, 109], [965, 388, 159], 10);
  t.tube(p, "interior", [965, 389, 159], [965, 376, 174], 6);
  // Pilot station with sloping display housings, recessed console and seat.
  t.slab(
    p,
    "interior",
    [
      [1145, 283],
      [1234, 253],
      [1417, 335],
      [1375, 370],
      [1274, 344],
    ],
    106,
    14,
  );
  t.wall(
    p,
    "interior",
    [
      [1228, 232, 183],
      [1315, 242, 199],
      [1339, 244, 198],
      [1400, 278, 191],
    ],
    [
      [1236, 284, 122],
      [1308, 308, 122],
      [1322, 309, 124],
      [1376, 340, 120],
    ],
  );
  t.slab(
    p,
    "interior",
    [
      [1162, 349],
      [1224, 333],
      [1276, 353],
      [1265, 373],
      [1194, 388],
    ],
    49,
    30,
  );
  t.slab(
    p,
    "interior",
    [
      [1149, 300],
      [1172, 296],
      [1190, 307],
      [1173, 314],
    ],
    123,
    24,
  );
  t.tube(p, "interior", [1198, 412, 6], [1198, 373, 52], 15);
  return p;
}
