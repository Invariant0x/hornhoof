// Rooms and ports are authored in Blender XY. On the walking plane Three
// uses (x, z) = (x, -y). One positive quarter turn maps (x,z) to (z,-x).
export type Bounds = { x: number; y: number; w: number; d: number };
export type Room = Bounds & { id: number; name?: string; turn?: number; source?: Bounds };
export type Point = { x: number; z: number };

const cardinal = [1, 0, -1, 0] as const;

export class Placement {
  private readonly c: number;
  private readonly s: number;
  private readonly tx: number;
  private readonly tz: number;
  readonly angle: number;
  readonly moved: boolean;

  constructor(room?: Room) {
    const q = (((room?.turn ?? 0) % 4) + 4) % 4;
    this.c = cardinal[q]!;
    this.s = cardinal[(q + 3) % 4]!;
    this.angle = (q * Math.PI) / 2;
    const origin = room?.source ?? room;
    this.tx = room && origin ? room.x - this.c * origin.x + this.s * origin.y : 0;
    this.tz = room && origin ? -room.y + this.s * origin.x + this.c * origin.y : 0;
    this.moved = Boolean(q || this.tx || this.tz);
  }

  deck(x: number, z: number): Point {
    return { x: this.tx + this.c * x + this.s * z, z: this.tz - this.s * x + this.c * z };
  }
  local(x: number, z: number): Point {
    const u = x - this.tx,
      v = z - this.tz;
    return { x: this.c * u - this.s * v, z: this.s * u + this.c * v };
  }
  // Apply after a local pose has been evaluated. This keeps hand IK,
  // chair offsets and the order of leaning and turning unchanged.
  place(root: { position: Point; rotation: { y: number } }) {
    const { x, z } = root.position;
    root.position.x = this.tx + this.c * x + this.s * z;
    root.position.z = this.tz - this.s * x + this.c * z;
    root.rotation.y += this.angle;
  }
}
export const original = new Placement();
