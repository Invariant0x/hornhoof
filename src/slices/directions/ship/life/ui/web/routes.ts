import type { FurnitureMove } from "@contract";
import { Furniture } from "./furnishings";
import { pilotPlaces, cabinPlaces, messPlaces } from "./tables";
import { Floor } from "./floor";
import { starterPaths, starterSeats, starterStops } from "./starter01";
import { furniture, type Seat } from "./seats";
import { Placement, original, type Room, type Point, type Bounds } from "./placement";
export type { Point } from "./placement";

export type Layout = {
  starter01?: boolean;
  furniture?: readonly FurnitureMove[];
  rooms: readonly Room[];
  links: readonly {
    a: number;
    b: number;
    start: [number, number];
    end: [number, number];
    builtIn?: boolean;
    custom?: boolean;
  }[];
};
type XZ = readonly [number, number];
export type Waypoint = {
  facing?: number;
  id: string;
  room: number;
  x: number;
  z: number;
  floor: number;
};
export function length(a: Point, b: Point) {
  return Math.hypot(b.x - a.x, b.z - a.z);
}

// Local paths avoid consoles, the raised maintenance hatch and the galley.
// Seat and berth endpoints are standing spots just outside the furniture.
// Entry/exit motions finish the last few centimetres in the character rig.
function sideOf(room: Bounds, point: Point) {
  const lateral = (point.x - room.x) / room.w;
  const fore = (point.z + room.y) / room.d;
  return Math.abs(lateral) > Math.abs(fore)
    ? lateral < 0
      ? "west"
      : "east"
    : fore < 0
      ? "north"
      : "south";
}
export class Routes {
  readonly seats = new Map<string, Seat>();
  private readonly floors = new Map<number, Floor>();
  private nodes = new Map<string, Waypoint>();
  private readonly rooms = new Map<number, Room>();
  private readonly frames = new Map<number, Placement>();
  frame(id: number) {
    return this.frames.get(id) ?? original;
  }
  private neighbours = new Map<Waypoint, Waypoint[]>();
  private add(id: string, room: number, x: number, z: number, floor = 0.052) {
    const n = { id, room, x, z, floor };
    this.nodes.set(id, n);
    this.neighbours.set(n, []);
    return n;
  }
  get(id: string) {
    const node = this.nodes.get(id);
    if (!node) throw new Error("Unknown waypoint " + id);
    return node;
  }
  has(id: string) {
    return this.nodes.has(id);
  }
  private join(...keys: string[]) {
    for (let i = 1; i < keys.length; i++) {
      const a = this.get(keys[i - 1]!),
        b = this.get(keys[i]!);
      this.neighbours.get(a)!.push(b);
      this.neighbours.get(b)!.push(a);
    }
  }
  private readonly fittings: Furniture;
  readonly starter01: boolean;
  private readonly active: ReadonlySet<number>;
  constructor(ids: ReadonlySet<number>, layout: Layout) {
    this.active = ids;
    this.starter01 = !!layout.starter01 && ids.size === 1 && ids.has(1);
    this.fittings = new Furniture(ids, this.starter01 ? [] : layout.furniture);
    for (const room of layout.rooms)
      if (ids.has(room.id)) {
        this.rooms.set(room.id, room);
        this.frames.set(room.id, new Placement(room));
      }
    if (this.starter01) {
      const frame = this.frame(1);
      for (const [id, p] of Object.entries(starterStops)) {
        const { x, z } = frame.deck(p.x, p.z);
        this.add(id, 1, x, z, 0);
      }
      for (const chain of starterPaths) this.join(...chain);
      for (const chair of starterSeats) this.seats.set(chair.id, chair);
      return;
    }
    const local = (room: number, data: Record<string, XZ>) => {
      for (const [id, [x, z]] of Object.entries(data)) this.add(id, room, x, z);
    };
    local(1, {
      helm: [7.01, 3.115],
      front: [6.16, 3.125],
      bow: [6.11, 1.547],
      bridge: [4.266, 1.55],
      byKettle: [4.964, ids.has(12) ? 1.64 : 1.869],
      kettle: [4.935, 1.427],
      corner: [2.363, 1.595],
      hub: [0.884, 1.772],
      aft: [-0.648, 1.745],
      bay: [-0.978, 1.127],
      tech: [2.306, 2.81],
      tools: [1.535, 2.77],
      mid: [1.156, 2.8],
      bunkTurn: [1.159, 1.83],
      spare: [1.112, 3.82],
      spareMid: [1.114, 3.095],
      spareTop: [1.116, 2.365],
      spareBow: [5.818, 3.14],
      east: [1.516, 1.894],
      vest: [1.563, 3.242],
      lower: [2.365, 3.595],
      port2: [2.582, 4.181],
      lookout: [6.959, 3.776],
      idle: [-1.17, 1.628],
      testBench: [1.973, 3.924],
    });
    for (const chair of pilotPlaces) this.add(chair.id, 1, chair.approach.x, chair.approach.z);
    this.join(
      "helm",
      "front",
      "tea",
      "bow",
      "byKettle",
      "bridge",
      "corner",
      "east",
      "hub",
      "aft",
      "bay",
    );
    this.join("bridge", "kettle");
    this.join("front", "break");
    this.join("helm", "lookout");
    this.join("front", "spareBow");
    this.join("tech", "tools", "mid", "spareMid", "spare");
    this.join("hub", "bunkTurn", "spareTop", "mid");
    this.join("bay", "idle", "aft");

    this.join("lower", "testBench");
    this.join("east", "tools", "vest", "lower", "port2");

    const links = layout.links.filter((l) => ids.has(l.a) && ids.has(l.b));
    const native = (id: number) =>
      links.some(
        (l) =>
          !l.custom &&
          (l.builtIn || id === 24) &&
          ((l.a === 1 && l.b === id) || (l.a === id && l.b === 1)),
      );
    const spine = native(13) || native(17) || native(24);
    local(1, { toBunks: [-1.208, 0.551] });
    this.join("bay", "toBunks");
    if (ids.has(10)) {
      local(10, {
        sink: [-2.386, 0.551],
        lampTurn: [-2.501, 0.837],
        turn: [-3.012, 0.837],
        deskTurn: [-3.012, 1.19],
        galley: [-3.24, 1.43],
        pantry: [-3.311, 2.196],
        rightBed: [-4.346, 1.526],
        rightLower: [-4.201, 1.539],
        leftLower: [-6.576, 1.484],
        coat: [-5.547, 1.57],
        leftBed: [-6.713, 1.484],
        books: [-6.827, 2.355],
      });
      const north = cabinPlaces[0]!;
      this.add(north.id, 10, north.approach.x, north.approach.z);
      this.join(
        "sink",
        "lampTurn",
        "turn",
        "deskTurn",
        "galley",
        "rightBed",
        "cup",
        "coat",
        "leftBed",
        "books",
      );
      this.join("galley", "pantry");
      this.join("rightBed", "rightLower");
      this.join("leftBed", "leftLower");
      if (ids.has(12)) {
        local(10, { leftSouth: [-6.713, 3.5], rightSouth: [-4.346, 3.5], reading: [-4.346, 2.39] });
        this.join("books", "leftSouth");
        this.join("rightBed", "reading", "rightSouth");
        this.join("books", "reading");
      }
    }
    if (!spine) {
      local(1, { study: [-0.545, 0.588], backup: [0.238, 0.559], upper: [0.884, 0.61] });
      this.join("bay", "study", "backup");
      this.join("hub", "upper");
    }
    if (spine) {
      local(27, {
        entry: [0.884, 1.105],
        elbow: [0.807, 0.613],
        seam: [0.302, -0.218],
        west: [0.202, -2.63],
        junction: [0.21, -4.004],
        pause: [0.137, -1.3],
      });
      this.join("hub", "entry", "elbow", "seam", "pause", "west", "junction");
    }
    if (ids.has(13)) {
      local(13, {
        grow: [2.765, -4.029],
        rack: [2.882, -4.574],
        garden: [4.22, -4.62],
        leaves: [6.12, -4.62],
        water: [7.452, -4.706],
      });
      this.join("grow", "rack", "garden", "leaves", "water");
      if (native(13)) {
        local(13, { growEntry: [2.367, -4.029] });
        this.join("growEntry", "grow");
      }
    }
    if (ids.has(17)) {
      local(17, {
        driveDoor: [-0.908, -6.117],
        driveAisle: [-1.336, -6.111],
        drive: [-2.379, -6.123],
        engineer: [-2.625, -6.99],
        driveSide: [-2.177, -7.1],
        pipe: [-2.257, -8.135],
        port12: [-2.7, -8.852],
      });
      this.join("driveDoor", "driveAisle", "drive", "engineer");
      this.join("drive", "driveSide", "pipe", "port12");
      if (native(17)) {
        local(17, { driveEntry: [0.166, -5.589], driveTurn: [-0.001, -6.111] });
        this.join("driveEntry", "driveTurn", "driveDoor");
      }
    }
    // Every furnished expansion bay reserves the path to the centre.
    // The command table at 03 is the exception: follow its perimeter.
    for (const room of this.rooms.values()) {
      if ([1, 10, 13, 17].includes(room.id)) continue;
      const r = room.source ? { id: room.id, ...room.source } : room;
      if (r.id === 3) {
        local(3, {
          cEast: [r.x + 4.054, -r.y - 0.71],
          cNorthEast: [r.x + 3.427, -r.y - 2.735],
          cNorth: [r.x, -r.y - 3.268],
          cNorthWest: [r.x - 3.674, -r.y - 3.268],
          cWest: [r.x - 4.061, -r.y],
          cSouthWest: [r.x - 3.577, -r.y + 3.531],
          cSouthEast: [r.x + 3.617, -r.y + 3.531],
          room3: [r.x, -r.y + 3.531],
        });
        this.join(
          "cEast",
          "cNorthEast",
          "cNorth",
          "cNorthWest",
          "cWest",
          "cSouthWest",
          "room3",
          "cSouthEast",
          "cEast",
        );
      } else this.add("room" + r.id, r.id, r.x, -r.y, 0.068);
      if (r.id === 11) {
        this.add("range", 11, r.x - 2.077, -r.y - 0.925, 0.068);
        this.join("room11", "range");
      }
      if (r.id === 12) {
        // Enter the small tables from the aisle, never through the long
        // counter that separates the banquette from the centre of the room.
        for (const chair of messPlaces(r)) {
          this.add(chair.id, 12, chair.approach.x, chair.approach.z, 0.068);
          this.join("room12", chair.id);
        }
      }
      if (r.id === 25) {
        for (const [id, offset] of [
          ["cabinWest", -1.54],
          ["cabinEast", 1.54],
        ] as const) {
          this.add(id, 25, r.x + offset, -r.y - 0.718, 0.068);
          this.add(id + "Door", 25, r.x + offset, -r.y, 0.068);
          this.join("room25", id + "Door", id);
        }
      }
    }
    // All points above are in the original mesh. Convert them once, then
    // attach the two sides of each link at the actual deck-space openings.
    for (const n of this.nodes.values()) {
      const frame = this.frame(n.room);
      if (frame.moved) Object.assign(n, frame.deck(n.x, n.z));
    }
    for (const link of links) {
      const { a, b, start, end } = link;
      if (link.builtIn && !link.custom && (a === 1 || b === 1)) {
        const id = a === 1 ? b : a;
        const pair = a === 1 ? end : start;
        if (id === 10 || id === 13 || id === 17) {
          const gate = "gate" + id;
          this.add(gate, id, pair[0], -pair[1], 0.087);
          this.join(
            id === 10 ? "toBunks" : "junction",
            gate,
            id === 10 ? "sink" : id === 13 ? "growEntry" : "driveEntry",
          );
          continue;
        }
      }
      const from = this.connect(a, b, start, !!link.custom);
      const to = this.connect(b, a, end, !!link.custom);
      if (from && to) this.join(from, to);
    }
    // Several of the default chair approaches also connect the original
    // passage graph. Preserve those aisle junctions, not their old seat IDs.
    for (const node of this.nodes.values()) {
      if (!this.fittings.affected(node.id)) continue;
      this.nodes.delete(node.id);
      node.id = "aisle-" + node.id;
      this.nodes.set(node.id, node);
    }
    for (const room of this.rooms.values())
      if (this.fittings.hasNewPositions(room.id)) this.aroundFurniture(room);
    for (const source of layout.rooms) {
      for (const fixture of furniture(source, ids)) {
        const seat = this.fittings.place(fixture);
        if (!seat) continue;
        const target = this.rooms.get(seat.room);
        if (!target) continue;
        if (!this.has(seat.id) && seat.approach) {
          const approach = seat.approach;
          this.onFloor(
            target,
            approach,
            seat.id,
            seat.relocated
              ? (p) => {
                  const q = this.frame(target.id).local(p.x, p.z);
                  return (
                    length(q, approach) < 0.73 && length(q, seat) > 0.4 && length(q, seat) < 1.045
                  );
                }
              : undefined,
          );
        }
        if (this.has(seat.id)) this.seats.set(seat.id, seat);
      }
    }
  }

  // Only rebuild edges touched by a moved item. Restoring old floor cells
  // is enough for deleted furniture. Connected rooms retain their door ids.
  private aroundFurniture(room: Room) {
    const frame = this.frame(room.id),
      grid = this.floor(room);
    const nodes = [...this.nodes.values()].filter((n) => n.room === room.id);
    const local = (p: Point) => frame.local(p.x, p.z);
    for (const n of nodes) {
      const from = local(n);
      if (!this.fittings.obstructs(room.id, from, from)) continue;
      const open = grid.route(from)?.path.at(-1);
      if (open) Object.assign(n, frame.deck(open.x, open.z));
    }
    let serial = 0;
    const members = new Set(nodes);
    for (const a of nodes)
      for (const b of this.neighbours.get(a)!) {
        if (!members.has(b) || a.id >= b.id) continue;
        const start = local(a),
          end = local(b);
        if (!this.fittings.obstructs(room.id, start, end)) continue;
        this.neighbours.set(
          a,
          this.neighbours.get(a)!.filter((p) => p !== b),
        );
        this.neighbours.set(
          b,
          this.neighbours.get(b)!.filter((p) => p !== a),
        );
        const path = grid.bypass(start, end, [], 0);
        if (!path) continue;
        let prev = a;
        for (const point of path) {
          const to = frame.deck(point.x, point.z);
          if (length(to, prev) < 0.035 || length(to, b) < 0.035) continue;
          const mid = this.add(
            "bend" + room.id + "." + serial++,
            room.id,
            to.x,
            to.z,
            room.id === 1 ? 0.052 : 0.068,
          );
          this.join(prev.id, mid.id);
          prev = mid;
        }
        this.join(prev.id, b.id);
      }
    // New junctions and corrected original positions are seeds for the
    // next local floor search, never the obsolete cell occupied by a desk.
    this.floors.delete(room.id);
  }

  private readonly direct = new Map<string, Floor>();
  private floor(room: Room, occupied = 0) {
    const key = room.id + occupied * 100;
    let grid = this.floors.get(key);
    if (!grid) {
      const frame = this.frame(room.id);
      const nodes = [...this.nodes.values()]
        .filter((p) => p.room === room.id && !p.id.startsWith("lane") && !this.projected.has(p.id))
        .map((p) => ({ id: p.id, ...frame.local(p.x, p.z) }));
      grid = new Floor(room, this.active, nodes, occupied, this.fittings, this.starter01);
      this.floors.set(key, grid);
    }
    return grid;
  }
  // Walk across clear cells of this room only. Keep the few turning points
  // shared by paths, but remove a manual destination when the order ends.
  private onFloor(
    room: Room,
    goal: Point,
    fixedId?: string,
    allowed?: (p: Point) => boolean,
    occupied = 0,
  ) {
    const frame = this.frame(room.id);
    const grid = this.floor(room, occupied);
    const route = grid.route(goal, allowed ? (p) => allowed(frame.deck(p.x, p.z)) : undefined);
    if (!route) return;
    let prev = route.origin;
    for (const [i, cell] of route.path.entries()) {
      const last = i === route.path.length - 1;
      const id = last
        ? (fixedId ?? "spot" + ++this.serial)
        : "lane" + room.id + "." + occupied + "." + cell.cell;
      if (!this.has(id)) {
        const p = frame.deck(cell.x, cell.z);
        const height =
          room.id === 3 && Math.hypot(p.x - room.x, p.z + room.y) < 2.95
            ? 0.176
            : room.id === 1
              ? 0.052
              : 0.068;
        this.add(id, room.id, p.x, p.z, this.starter01 ? 0 : height);
        this.join(prev, id);
      }
      prev = id;
    }
    if (!fixedId) {
      this.projected.add(prev);
      this.direct.set(prev, grid);
    }
    return prev;
  }

  // A room can be the first or second endpoint, rotated in any direction,
  // and have a completely different neighbour. Identify a door in its own
  // frame, where its reserved aisle and furniture are fixed.
  private connect(id: number, peer: number, pair: XZ, custom: boolean) {
    const room = this.rooms.get(id);
    if (!room) return;
    const box = room.source ?? room;
    const frame = this.frame(id);
    const point = frame.local(pair[0], -pair[1]);
    const keyBase = id + "-" + peer;
    let key = keyBase;
    for (let n = 2; this.has(key); n++) key = keyBase + "." + n;
    this.add(key, id, pair[0], -pair[1], 0.1);
    const via = (x: number, z: number, root: string) => {
      const landing = key + "-landing";
      const p = frame.deck(x, z);
      this.add(landing, id, p.x, p.z, 0.068);
      this.join(root, landing, key);
    };
    const wall = sideOf(box, point);
    if (id === 1) {
      const root =
        !custom && peer === 24
          ? "west"
          : point.z > 3
            ? "port2"
            : point.x < -0.7
              ? "toBunks"
              : this.has("upper")
                ? "upper"
                : "elbow";
      this.join(root, key);
    } else if (id === 10) {
      if (point.x < box.x) via(-7.745, 2.635, "books");
      else this.join("sink", key);
    } else if (id === 13) {
      this.join(point.x < box.x ? "grow" : "water", key);
    } else if (id === 17) {
      this.join(point.z < -box.y ? "port12" : "driveDoor", key);
    } else if (id === 3) {
      if (wall === "west" || wall === "east") this.join(key, wall === "west" ? "cWest" : "cEast");
      else {
        const upper = wall === "north";
        via(point.x, -box.y + (upper ? -3.268 : 3.531), upper ? "cNorthWest" : "cSouthWest");
        this.join(key + "-landing", upper ? "cNorth" : "room3");
      }
    } else if ((id === 8 || id === 21) && wall === "west") {
      via(point.x + 0.377, -box.y + 0.167 * Math.sign(box.y + point.z), "room" + id);
    } else this.join("room" + id, key);
    return key;
  }

  // A free move snaps to the nearest point of an unobstructed aisle.
  // Terminal nodes never create shortcuts between two unconnected rooms.
  private serial = 0;
  private projected = new Set<string>();
  private place(from: Waypoint, to: Waypoint, room: number, k: number) {
    const id = "spot" + ++this.serial;
    const point = this.add(
      id,
      room,
      from.x + (to.x - from.x) * k,
      from.z + (to.z - from.z) * k,
      from.floor + (to.floor - from.floor) * k,
    );
    this.projected.add(id);
    this.join(from.id, id);
    if (from !== to) this.join(id, to.id);
    return point.id;
  }
  discard(id: string) {
    if (!this.projected.delete(id)) return;
    this.direct.delete(id);
    const point = this.get(id);
    for (const neighbour of this.neighbours.get(point)!) {
      const edges = this.neighbours.get(neighbour)!;
      edges.splice(edges.indexOf(point), 1);
    }
    this.nodes.delete(id);
    this.neighbours.delete(point);
  }
  closest(x: number, z: number, allowed?: (p: Point) => boolean, occupied = 0) {
    if (!Number.isFinite(x) || !Number.isFinite(z)) return;
    // The forward cabin tapers to the observation glass. A point outside
    // the sill must not snap into a habitable part of the rectangular bounds.
    if (!this.starter01 && x > 6.22 && x <= 10.15 && z >= 0.05 && z <= 4.646) {
      const radius =
        x <= 8.41 ? 2.2975 - ((x - 6.22) * 0.331) / 2.19 : 1.9665 - ((x - 8.41) * 1.2925) / 1.74;
      if (Math.abs(z - 2.3485) > radius - 0.18) return;
    }
    const floor = [...this.rooms.values()].find(
      (r) => Math.abs(x - r.x) <= r.w / 2 && Math.abs(z + r.y) <= r.d / 2,
    );
    if (this.starter01 && !floor) return;
    if (floor) {
      const point = this.onFloor(
        floor,
        this.frame(floor.id).local(x, z),
        undefined,
        allowed,
        floor.id === 1 ? occupied : 0,
      );
      if (point || this.starter01) return point;
    }
    const spine = this.has("west") && x >= -0.819 && x <= 1.33 && z >= -5.11 && z < 1;
    const owner = floor?.id ?? (spine ? 27 : undefined);
    let best = Infinity,
      chosen: { a: Waypoint; b: Waypoint; k: number; room: number } | undefined;
    for (const [a, adjacent] of this.neighbours) {
      if (this.projected.has(a.id)) continue;
      for (const b of adjacent) {
        if (this.projected.has(b.id) || a.id >= b.id) continue;
        if (owner !== undefined && a.room !== owner && b.room !== owner) continue;
        const ux = b.x - a.x,
          uz = b.z - a.z;
        const squared = ux * ux + uz * uz;
        if (squared < 1e-12) continue;
        const k = Math.min(1, Math.max(0, ((x - a.x) * ux + (z - a.z) * uz) / squared));
        const d = Math.hypot(x - (a.x + ux * k), z - (a.z + uz * k));
        if (d >= best || (allowed && !allowed({ x: a.x + ux * k, z: a.z + uz * k }))) continue;
        best = d;
        chosen = { a, b, k, room: k < 0.5 ? a.room : b.room };
      }
    }
    if (!chosen || best > (owner === undefined ? 0.66 : 4.9)) return;
    const { a, b, k, room } = chosen;
    return this.place(a, b, room, k);
  }
  // Deck position of a point on a life surface: Blender XY metres in the
  // source room, carried by the pose of its furniture and the room frame.
  locate(room: number, code: number | undefined, x: number, y: number) {
    const carried = this.fittings.carry(code, room, { x, z: -y });
    if (!carried || !this.rooms.has(carried.room)) return;
    const frame = this.frame(carried.room);
    return {
      room: carried.room,
      ...frame.deck(carried.x, carried.z),
      angle: carried.angle + frame.angle,
    };
  }
  stopAt(point: Point) {
    const site = this.closest(point.x, point.z);
    if (!site) return;
    const node = this.get(site);
    if (length(node, point) > 0.09) {
      this.discard(site);
      return;
    }
    node.x = point.x;
    node.z = point.z;
    return site;
  }
  standing(id: string) {
    const node = this.get(id);
    return this.place(node, node, node.room, 0);
  }
  post(room: number, slot = 0, busy?: readonly Point[]) {
    if (!busy) {
      if (room === 3 && this.has("council" + slot)) return "council" + slot;
      const fixed: Record<number, string> = {
        1: "bridge",
        10: "galley",
        13: "water",
        17: "drive",
        27: "pause",
      };
      const site = fixed[room] ?? "room" + room;
      return this.has(site) ? this.standing(site) : undefined;
    }
    const quarters = this.rooms.get(room);
    if (!quarters) return;
    const box = quarters.source ?? quarters;
    const angle = (slot * Math.PI) / 3 + 0.32;
    const goal = {
      x: box.x + 0.31 * box.w * Math.cos(angle),
      z: -box.y + 0.26 * box.d * Math.sin(angle),
    };
    const approaches = [...this.nodes.values()].filter(
      (n) => n.room === room && !this.projected.has(n.id) && !n.id.startsWith("lane"),
    );
    for (const gap of [0.82, 0.65, 0.56]) {
      const point = this.onFloor(
        quarters,
        goal,
        undefined,
        (p) =>
          busy.every((q) => length(p, q) >= gap) &&
          (gap < 0.6 || approaches.every((q) => length(p, q) > 0.48)),
      );
      if (point) return point;
    }
  }
  // Search only the selected room's walkable floor. In the galley and the
  // council hall the room centre lies on the island or the circular table.
  meetingSpot(roomId: number, at: Point, slot: number, busy: readonly Point[], occupied: number) {
    const room = this.rooms.get(roomId);
    if (!room) return;
    const center = roomId === 3 || roomId === 11 ? { x: room.x, z: -room.y } : at;
    const angle = slot * 2.39996;
    const radius = roomId === 3 ? 3.64 : 1.45;
    const goal = this.frame(roomId).local(
      center.x + radius * Math.cos(angle),
      center.z + radius * Math.sin(angle),
    );
    const site = this.onFloor(
      room,
      goal,
      undefined,
      (p) => length(p, center) < radius + 1.35 && busy.every((q) => length(p, q) > 0.665),
      roomId === 1 ? occupied : 0,
    );
    if (site) {
      const point = this.get(site);
      point.facing = Math.atan2(point.z - center.z, center.x - point.x);
    }
    return site;
  }

  clearOfMats(site: string, occupied: number) {
    if (!this.starter01 || !occupied) return true;
    const node = this.get(site);
    const room = this.rooms.get(node.room);
    if (!room) return false;
    const p = this.frame(node.room).local(node.x, node.z);
    return this.floor(room, occupied).clear(p, p);
  }

  // Resolve line of sight against the baked floor in its original frame.
  // A doorway or a change in floor height always remains a fixed waypoint.
  walkPath(path: Waypoint[], occupied: number) {
    // A deployed mat can cover a daytime waypoint as well as the straight
    // shortcut. Rebuild the affected single-room route through open cells.
    if (this.starter01 && occupied && path.length > 1) {
      const room = this.rooms.get(1)!;
      const frame = this.frame(1);
      const first = path[0]!,
        last = path.at(-1)!;
      const a = frame.local(first.x, first.z),
        b = frame.local(last.x, last.z);
      const grid = this.floor(room, occupied);
      if (grid.clear(a, b)) return [first, last];
      const detour = grid.bypass(a, b, [], 0);
      if (!detour) return [];
      const bends = detour.slice(1, -1).map(({ x, z }) => ({
        id: "pass",
        room: 1,
        floor: 0,
        ...frame.deck(x, z),
      }));
      return [first, ...bends, last];
    }
    const out: Waypoint[] = [];
    for (let i = 0; i < path.length; ) {
      const a = path[i]!;
      out.push(a);
      ++i;
      const room = this.rooms.get(a.room);
      if (!room || i === path.length) continue;
      const frame = this.frame(a.room);
      const grid = this.floor(room, a.room === 1 ? occupied : 0);
      const local = frame.local(a.x, a.z);
      for (let j = i + 1; j < path.length; j++) {
        const b = path[j]!,
          prev = path[j - 1]!;
        if (
          a.room !== b.room ||
          a.room !== prev.room ||
          Math.abs(a.floor - prev.floor) > 0.02 ||
          Math.abs(a.floor - b.floor) > 0.02
        )
          break;
        if (grid.clear(local, frame.local(b.x, b.z))) i = j;
      }
    }
    return out;
  }

  bypass(path: Waypoint[], blocked: readonly Point[], radius: number, occupied = 0) {
    const result: Waypoint[] = [];
    for (let i = 0; i < path.length; ) {
      const first = path[i]!;
      let j = i;
      while (j + 1 < path.length && path[j + 1]!.room === first.room) j++;
      const end = path[j]!,
        room = this.rooms.get(first.room);
      const intersects =
        room &&
        j > i &&
        blocked.some((c) => {
          for (let k = i; k < j; k++) {
            const a = path[k]!,
              b = path[k + 1]!,
              x = b.x - a.x,
              z = b.z - a.z;
            const t = Math.max(
              0,
              Math.min(1, ((c.x - a.x) * x + (c.z - a.z) * z) / (x * x + z * z || 1)),
            );
            if ((c.x - a.x - x * t) ** 2 + (c.z - a.z - z * t) ** 2 < radius ** 2) return true;
          }
          return false;
        });
      if (intersects && room) {
        const f = this.frame(first.room);
        const detour = this.floor(room, first.room === 1 ? occupied : 0).bypass(
          f.local(first.x, first.z),
          f.local(end.x, end.z),
          blocked.map((p) => f.local(p.x, p.z)),
          radius,
        );
        if (detour) {
          result.push(first);
          for (const p of detour) {
            const point = f.deck(p.x, p.z);
            if (length(point, first) < 0.06 || length(point, end) < 0.06) continue;
            result.push({
              id: "pass",
              room: first.room,
              ...point,
              floor: this.starter01 ? 0 : first.room === 1 ? 0.052 : 0.068,
            });
          }
          result.push(end);
        } else result.push(...path.slice(i, j + 1));
      } else result.push(...path.slice(i, j + 1));
      i = j + 1;
    }
    return result;
  }
  // Paths are built when an assignment changes, never in the animation loop.
  path(origin: string, destination: string): Waypoint[] {
    if (!this.has(origin) || !this.has(destination)) return [];
    const start = this.get(origin),
      end = this.get(destination);
    if (start !== end && start.room === end.room && this.projected.has(destination)) {
      const frame = this.frame(start.room);
      if (
        this.direct
          .get(destination)
          ?.clear(frame.local(start.x, start.z), frame.local(end.x, end.z))
      )
        return [start, end];
    }
    const parents = new Map<Waypoint, Waypoint>();
    const costs = new Map([[start, 0]]);
    const pending = new Set([start]);
    while (pending.size) {
      let n = pending.values().next().value!;
      for (const option of pending) if (costs.get(option)! < costs.get(n)!) n = option;
      if (n === end) {
        const trail = [n];
        while (n !== start) {
          n = parents.get(n)!;
          trail.unshift(n);
        }
        return trail;
      }
      pending.delete(n);
      for (const next of this.neighbours.get(n)!) {
        const cost = costs.get(n)! + length(n, next);
        if (cost >= (costs.get(next) ?? Infinity)) continue;
        pending.add(next);
        parents.set(next, n);
        costs.set(next, cost);
      }
    }
    return [];
  }
}
