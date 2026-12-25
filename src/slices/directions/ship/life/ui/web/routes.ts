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
  private get(id: string) {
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
    for (const source of layout.rooms)
      for (const fixture of furniture(source, ids)) {
        const seat = this.fittings.place(fixture);
        if (seat && this.rooms.has(seat.room)) this.seats.set(seat.id, seat);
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
      const open = grid.open(from);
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
        const path = grid.bypass(start, end);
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

  private floor(room: Room) {
    let grid = this.floors.get(room.id);
    if (!grid) {
      const frame = this.frame(room.id);
      const nodes = [...this.nodes.values()]
        .filter((p) => p.room === room.id)
        .map((p) => ({ id: p.id, ...frame.local(p.x, p.z) }));
      grid = new Floor(room, this.active, nodes, this.fittings, this.starter01);
      this.floors.set(room.id, grid);
    }
    return grid;
  }
  roomAt(x: number, z: number) {
    for (const r of this.rooms.values())
      if (Math.abs(x - r.x) <= r.w / 2 && Math.abs(z + r.y) <= r.d / 2) return r.id;
  }
  private height(room: number) {
    return this.starter01 ? 0 : room === 1 ? 0.052 : 0.068;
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

  // A clear straight line or a way round the furniture inside one compartment.
  private within(a: Waypoint, b: Waypoint) {
    const room = this.rooms.get(a.room);
    if (!room) return;
    const frame = this.frame(a.room),
      grid = this.floor(room);
    const from = frame.local(a.x, a.z),
      to = frame.local(b.x, b.z);
    if (grid.clear(from, to)) return [a, b];
    const detour = grid.bypass(from, to);
    if (!detour) return;
    const bends = detour.slice(1, -1).map((p) => ({
      id: "bend",
      room: a.room,
      floor: a.floor,
      ...frame.deck(p.x, p.z),
    }));
    return [a, ...bends, b];
  }
  // Where the way leaves this end: every node in sight of it, else the nearest one.
  private entries(end: Waypoint) {
    const nodes = [...this.nodes.values()].filter((n) => n.room === end.room);
    const room = this.rooms.get(end.room);
    const frame = this.frame(end.room);
    const seen = room
      ? nodes.filter((n) => this.floor(room).clear(frame.local(end.x, end.z), frame.local(n.x, n.z)))
      : [];
    if (seen.length) return seen;
    return nodes.sort((a, b) => length(a, end) - length(b, end)).slice(0, 1);
  }
  // Shortest way over the authored aisles and doorways.
  private aisles(a: Waypoint, b: Waypoint) {
    const goals = new Set(this.entries(b));
    const parents = new Map<Waypoint, Waypoint>();
    const costs = new Map(this.entries(a).map((n) => [n, length(a, n)]));
    const pending = new Set(costs.keys());
    let best: Waypoint | undefined,
      total = Infinity;
    while (pending.size) {
      let n = pending.values().next().value!;
      for (const option of pending) if (costs.get(option)! < costs.get(n)!) n = option;
      pending.delete(n);
      const whole = costs.get(n)! + length(n, b);
      if (goals.has(n) && whole < total) {
        best = n;
        total = whole;
      }
      for (const next of this.neighbours.get(n)!) {
        const cost = costs.get(n)! + length(n, next);
        if (cost >= (costs.get(next) ?? Infinity)) continue;
        pending.add(next);
        parents.set(next, n);
        costs.set(next, cost);
      }
    }
    if (!best) return;
    const trail = [best];
    while (parents.has(trail[0]!)) trail.unshift(parents.get(trail[0]!)!);
    return [a, ...trail, b];
  }
  // Resolve line of sight against the baked floor in its original frame.
  // A doorway or a change in floor height always remains a fixed waypoint.
  private straighten(path: Waypoint[]) {
    const out: Waypoint[] = [];
    for (let i = 0; i < path.length; ) {
      const a = path[i]!;
      out.push(a);
      ++i;
      const room = this.rooms.get(a.room);
      if (!room || i === path.length) continue;
      const frame = this.frame(a.room);
      const grid = this.floor(room);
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
  /** The way between two points of the deck. The same ends give the same way on every screen. */
  way(from: Point & { room: number }, to: Point & { room: number }): Waypoint[] {
    const end = (p: Point & { room: number }, id: string) => ({
      id,
      room: p.room,
      x: p.x,
      z: p.z,
      floor: this.height(p.room),
    });
    const a = end(from, "from"),
      b = end(to, "to");
    if (a.room === b.room) {
      const near = this.within(a, b);
      if (near) return near;
    }
    const far = this.aisles(a, b);
    return far ? this.straighten(far) : [a, b];
  }
}
