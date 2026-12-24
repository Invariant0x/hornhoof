import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import collarUrl from "./assets/models/collar.glb?url";
import { group, point, type Parts, type Survey } from "./parts";
const axis = new T.Vector3(0.51, 0, 0.86).normalize();
const forward = new T.Vector3(0.858, 0, -0.514).normalize();
export function hull(parent: T.Group, t: Parts) {
  const keel = group(parent);
  // Angled bow and the service panels on the side facing the camera.
  const edge: Survey[] = [
    [347, 688, 55],
    [419, 688, 60],
    [469, 709, 39],
    [713, 648, 42],
    [959, 577, 52],
    [984, 555, 72],
    [1162, 496, 86],
    [1191, 436, 144],
    [1387, 387, 141],
    [1453, 285, 244],
    [1515, 270, 241],
    [1551, 390, 103],
  ];
  const underside: Survey[] = [
    [348, 800, -54],
    [400, 844, -94],
    [459, 837, -95],
    [714, 765, -84],
    [959, 701, -77],
    [984, 690, -75],
    [1160, 641, -74],
    [1210, 623, -74],
    [1393, 573, -73],
    [1464, 522, -47],
    [1508, 455, -13],
    [1550, 390, 100],
  ];
  t.wall(keel, "deck", edge, underside);
  t.face(keel, "deck", [
    [402, 699, 55],
    [468, 702, 44],
    [958, 572, 52],
    [987, 554, 76],
    [1158, 491, 90],
    [1191, 436, 144],
    [1394, 386, 142],
    [1382, 411, 126],
    [1201, 465, 111],
    [1173, 515, 70],
    [979, 568, 59],
    [961, 600, 29],
    [466, 724, 28],
  ]);
  t.face(keel, "deck", [
    [1270, 114, 285],
    [1293, 109, 279],
    [1479, 238, 238],
    [1516, 268, 229],
    [1452, 289, 221],
    [1386, 390, 126],
    [1356, 401, 120],
    [1418, 302, 221],
    [1415, 267, 232],
  ]);
  t.face(keel, "deck", [
    [110, 453, 115],
    [124, 425, 160],
    [226, 381, 197],
    [307, 301, 290],
    [349, 311, 286],
    [288, 443, 164],
    [402, 685, 48],
    [369, 786, -56],
    [286, 733, -79],
    [198, 559, -25],
    [121, 523, 24],
  ]);
  t.face(keel, "deck", [
    [118, 423, 162],
    [219, 395, 197],
    [272, 445, 174],
    [358, 511, 188],
    [421, 691, 61],
    [470, 706, 51],
    [447, 773, -22],
    [355, 763, -51],
    [320, 614, 94],
    [210, 521, 107],
    [108, 476, 110],
  ]);
  t.wall(
    keel,
    "deck",
    [
      [125, 425, 170],
      [217, 462, 180],
      [352, 511, 185],
      [418, 690, 56],
    ],
    [
      [125, 515, 56],
      [223, 533, 83],
      [326, 577, 110],
      [389, 707, 34],
    ],
  );
  t.wall(
    keel,
    "deck",
    [
      [220, 392, 204],
      [310, 302, 296],
      [344, 320, 282],
    ],
    [
      [262, 445, 167],
      [331, 454, 170],
      [355, 545, 62],
    ],
  );
  t.face(keel, "deck", [
    [115, 455, 119],
    [196, 472, 123],
    [344, 584, 99],
    [368, 787, -73],
    [346, 808, -95],
    [271, 755, -87],
    [184, 576, -3],
    [121, 516, 65],
  ]);
  // Recessed docking lock, straight guides and four clamps.
  const center = point([1340, 536, 65]);
  t.shaft(keel, "deck", center, axis, [
    [0, -145],
    [80, -145],
    [81, -92],
    [72, -64],
    [79, -56],
    [78, -41],
    [82, -30],
    [83, -7],
    [75, 3],
    [60, 9],
    [54, 2],
    [54, -27],
    [45, -30],
    [42, -53],
    [0, -53],
  ]);
  for (const [x, y] of [
    [1239, 492],
    [1236, 581],
    [1391, 436],
    [1388, 547],
  ] as const) {
    const h = y > 530 ? 66 : 154;
    t.slab(
      keel,
      "deck",
      [
        [x - 23, y - 8],
        [x + 8, y - 15],
        [x + 29, y],
        [x + 2, y + 9],
      ],
      h,
      h - 30,
    );
  }
  const collar = group(keel, center);
  collar.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), axis);
  collar.scale.set(73, 36, 73);
  const steel = new T.MeshStandardMaterial({
    color: 0x534036,
    metalness: 0.58,
    roughness: 0.41,
  });
  new GLTFLoader().load(collarUrl, ({ scene }) => {
    if (!parent.parent) return;
    scene.traverse((o) => {
      if (o instanceof T.Mesh) o.material = steel;
    });
    collar.add(scene);
  });
  // Guard bars and fuel return pipes.
  for (const [a, b] of [
    [
      [755, 725, -40],
      [875, 693, -40],
    ],
    [
      [779, 695, -17],
      [878, 671, -17],
    ],
    [
      [609, 288, 280],
      [800, 245, 280],
    ],
    [
      [351, 745, -18],
      [402, 790, -18],
    ],
  ] as [Survey, Survey][])
    t.tube(keel, "deck", a, b, 5);
  const jets: T.Group[] = [];
  const plasmaUniforms: { value: number }[] = [];
  for (const [u, v] of [
    [180, 628],
    [259, 718],
  ] as const) {
    const nozzle = point([u, v, 45]);
    const profile: [number, number][] = [
      [0, 142],
      [61, 142],
      [62, 119],
      [58, 100],
      [53, 96],
      [56, 88],
      [54, 81],
      [54, 65],
      [56, 63],
      [55, 48],
      [52, 46],
      [52, 8],
      [48, 0],
      [43, 0],
      [42, 14],
      [39, 30],
      [0, 33],
    ];
    t.shaft(keel, "deck", nozzle, forward, profile);
    const engine = group(parent, nozzle);
    engine.quaternion.setFromUnitVectors(new T.Vector3(1, 0, 0), forward);
    jets.push(engine);
    const j = new T.Mesh(
      new T.CircleGeometry(30, 48),
      new T.MeshBasicMaterial({
        color: 0xb8efff,
        side: T.DoubleSide,
        transparent: true,
        opacity: 0.7,
      }),
    );
    j.rotation.y = -Math.PI / 2;
    j.position.x = 15;
    engine.add(j);
    t.glow(engine, new T.Vector3(-6, 0, 0), 0x63caff, 145, 0.76);
    const mat = new T.ShaderMaterial({
      transparent: true,
      depthWrite: false,
      side: T.DoubleSide,
      uniforms: { clock: { value: 0 } },
      vertexShader: `varying vec2 v;void main(){v=uv;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}`,
      fragmentShader: `varying vec2 v;uniform float clock;
     void main(){
       float d=1.-v.x;
       float r=(v.y-.5)*2.;
       float falloff=exp(-r*r*(6.+d*13.))*pow(v.x,1.8);
       float w=.90+.09*sin(18.*d-4.5*clock);
       vec3 tint=mix(vec3(.80,.98,1.),vec3(.06,.47,1.),min(1.,d*2.+abs(r)*2.));
       gl_FragColor=vec4(tint,w*falloff*smoothstep(0.,55.,gl_FragCoord.x));
     }`,
    });
    const o = new T.Mesh(new T.PlaneGeometry(296, 158), mat);
    o.position.x = -148;
    o.rotation.x = -0.22;
    engine.add(o);
    plasmaUniforms.push(mat.uniforms.clock!);
  }
  // The top and window band are independent solid subassemblies.
  const lid = group(parent),
    visor = group(parent);
  const spine: Survey[] = [
    [139, 435, 180],
    [194, 407, 211],
    [308, 302, 307],
    [570, 234, 307],
    [772, 174, 325],
    [968, 133, 330],
    [1166, 109, 312],
    [1278, 107, 288],
    [1486, 245, 249],
  ];
  const eave: Survey[] = [
    [205, 498, 206],
    [328, 523, 248],
    [498, 515, 222],
    [706, 466, 210],
    [854, 429, 214],
    [1060, 391, 191],
    [1226, 355, 188],
    [1383, 324, 169],
    [1478, 271, 211],
  ];
  t.wall(lid, "exterior", spine, eave);
  const sill: Survey[] = [
    [205, 537, 163],
    [342, 579, 185],
    [471, 589, 140],
    [663, 538, 139],
    [879, 493, 141],
    [1058, 451, 140],
    [1224, 413, 121],
    [1393, 375, 119],
    [1461, 327, 170],
  ];
  t.wall(visor, "exterior", eave, sill);
  t.wall(visor, "exterior", sill, [
    [209, 558, 133],
    [384, 689, 74],
    [460, 705, 47],
    [671, 655, 47],
    [883, 596, 47],
    [1048, 551, 53],
    [1202, 486, 87],
    [1392, 405, 104],
    [1462, 328, 164],
  ]);
  t.face(visor, "exterior", [
    [110, 465, 127],
    [139, 434, 180],
    [226, 463, 201],
    [326, 517, 233],
    [362, 559, 205],
    [399, 685, 50],
    [224, 540, 111],
    [125, 514, 82],
  ]);
  t.slab(
    lid,
    "exterior",
    [
      [817, 279],
      [959, 253],
      [1028, 300],
      [883, 334],
    ],
    303,
    285,
  );
  t.slab(
    lid,
    "exterior",
    [
      [492, 352],
      [604, 336],
      [666, 380],
      [530, 403],
    ],
    287,
    270,
  );
  t.slab(
    lid,
    "exterior",
    [
      [1035, 209],
      [1219, 171],
      [1266, 207],
      [1098, 247],
    ],
    307,
    282,
  );
  const covers = new Map<T.Material, T.Material>();
  for (const g of [lid, visor])
    g.traverse((o) => {
      if (!(o instanceof T.Mesh)) return;
      if (!covers.has(o.material)) {
        const copy = o.material.clone();
        copy.transparent = true;
        covers.set(o.material, copy);
      }
      o.material = covers.get(o.material);
    });
  return (time: number, open: number) => {
    lid.visible = visor.visible = open < 0.999;
    const lift = open * open;
    lid.position.set(0, 350 * lift, -110 * lift);
    visor.position.set(0, -245 * lift, 46 * lift);
    for (const m of covers.values()) {
      m.opacity = 1 - Math.min(1, open * 1.36);
      m.depthWrite = open < 0.5;
    }
    jets.forEach((j, i) => {
      j.scale.x = 0.87 + 0.09 * Math.sin(time * 3.3 + i * 0.65);
      plasmaUniforms[i]!.value = time + i * 0.75;
    });
  };
}
