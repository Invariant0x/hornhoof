// Turns the world's snapshot into what figures and things are shown now. Nothing is decided here:
// the same snapshot at the same moment gives the same picture on every screen.
import type { WorldPerson, WorldPlace, WorldSnapshot, WorldThing } from "../../../routines/contract/world";
import type { FigureState, Pose, Support } from "./figure";
import { Routes, length, type Layout } from "./routes";

export type ItemPlace =
  | { item: WorldThing; hand: string }
  | { item: WorldThing; at: { x: number; y: number; z: number; yaw: number } };

const clamp = (t: number) => Math.min(1, Math.max(0, t));

type Shown = { state: FigureState; person: WorldPerson; walk?: FigureState["walk"] };

// The one place where the world's compartment plane [x, y] becomes the scene's: (x, height, -y).
// A facing in radians is the figure's yaw as it is.
const drawn = ([x, y]: readonly [number, number, ...number[]]) => ({ x, z: -y });

export class Director {
  readonly routes: Routes;
  private snapshot?: WorldSnapshot;
  private received = 0;
  private shown: Shown[] = [];
  private places = new Map<string, WorldPlace>();
  /** Ways already found, kept while their step lasts. */
  private ways = new Map<string, NonNullable<FigureState["walk"]>>();
  /** Every person as they are now. The same objects until the next snapshot. */
  readonly states: FigureState[] = [];
  /** Where every thing is drawn, in deck coordinates. */
  things: ItemPlace[] = [];
  now = 0;
  constructor(ids: ReadonlySet<number>, layout: Layout) {
    this.routes = new Routes(ids, layout);
  }
  /** `time` is the scene's own clock: between snapshots the ship's seconds run on by it. */
  advance(time: number, snapshot: WorldSnapshot) {
    if (snapshot !== this.snapshot) this.read(time, snapshot);
    this.now = snapshot.seconds + (snapshot.paused ? 0 : Math.max(0, time - this.received));
    for (const shown of this.shown) this.move(shown);
    return this.states;
  }
  private read(time: number, snapshot: WorldSnapshot) {
    this.snapshot = snapshot;
    this.received = time;
    this.places = new Map(snapshot.places.map((p) => [p.id, p]));
    const ways = new Map<string, NonNullable<FigureState["walk"]>>();
    this.shown = snapshot.people.map((person) => this.prepare(person, ways));
    this.ways = ways;
    this.states.length = 0;
    for (const { state } of this.shown) this.states.push(state);
    this.things = this.placed(snapshot);
  }
  private deck(room: number, at: readonly [number, number, ...number[]]) {
    const { x, z } = drawn(at);
    return this.routes.frame(room).deck(x, z);
  }
  private support(id: string | undefined): Support | undefined {
    const place = id ? this.places.get(id) : undefined;
    if (!place || (place.kind !== "seat" && place.kind !== "bed")) return;
    const approach = drawn(place.approach);
    return { kind: place.kind, place: place.id, ...drawn(place.at), y: place.at[2], facing: place.facing ?? 0, approach };
  }
  private prepare(person: WorldPerson, ways: Map<string, NonNullable<FigureState["walk"]>>): Shown {
    const frame = this.routes.frame(person.room);
    const { step } = person;
    const state: FigureState = {
      id: person.id,
      room: person.room,
      frame,
      position: this.deck(person.room, person.at),
      facing: person.facing + frame.angle,
      pose: person.pose as Pose,
      settled: 1,
      support: this.support(person.place),
      holding: this.snapshot!.things.find((t) => t.id === person.holding),
      reaching: this.reaching(step),
      working: !!person.work,
      doing: person.doing,
      manner: person.manner,
    };
    if (step?.kind !== "go" || !step.end) return { state, person };
    const key = [person.id, step.since, person.room, person.at, step.end.room, step.end.at].join("|");
    const walk = this.ways.get(key) ?? this.walk(person, Math.max(0.001, step.until - step.since));
    ways.set(key, walk);
    return { state, person, walk };
  }
  private walk(person: WorldPerson, seconds: number): NonNullable<FigureState["walk"]> {
    const end = person.step!.end!;
    const path = this.routes.way(
      { room: person.room, ...this.deck(person.room, person.at) },
      { room: end.room, ...this.deck(end.room, end.at) },
    );
    let len = 0;
    for (let i = 1; i < path.length; i++) len += length(path[i - 1]!, path[i]!);
    return { path, seconds, elapsed: 0, speed: len / seconds };
  }
  // Hands busy while taking, putting or giving: at the height of the place, else at the chest.
  private reaching(step: WorldPerson["step"]) {
    if (!step || (step.kind !== "take" && step.kind !== "put" && step.kind !== "give")) return;
    const place = step.place ? this.places.get(step.place) : undefined;
    return place ? (place.slots?.[0] ?? place.at)[2] : 1;
  }
  private move({ state, person, walk }: Shown) {
    const step = person.step;
    if (!step) return;
    const passed = Math.max(0, this.now - step.since);
    if (step.kind === "pose") state.settled = clamp(passed / Math.max(0.001, step.until - step.since));
    if (!walk) return;
    walk.elapsed = Math.min(walk.seconds, passed);
    state.walk = walk;
    // The room changes half way over the doorway it passes.
    state.room = walk.elapsed < walk.seconds / 2 ? person.room : walk.path.at(-1)!.room;
  }
  /** A deck point as the compartment it is in and the metres of its own frame. */
  locate(x: number, z: number): { room: number; at: [number, number] } | undefined {
    const room = this.routes.roomAt(x, z);
    if (room === undefined) return;
    const own = this.routes.frame(room).local(x, z);
    return { room, at: [own.x, -own.z] };
  }
  /** Seats the captain can point at, in deck coordinates. */
  seats() {
    return (this.snapshot?.places ?? [])
      .filter((place) => place.kind === "seat")
      .map(({ id, room, at }) => {
        const owner = this.snapshot!.people.find((p) => p.place === id || p.step?.place === id);
        return { id, ...this.deck(room, at), y: at[2], occupiedBy: owner?.id };
      });
  }
  private slot(place: WorldPlace, index: number) {
    const at = place.slots?.[index] ?? place.at;
    return { ...this.deck(place.room, at), y: at[2], yaw: this.routes.frame(place.room).angle + (place.facing ?? 0) };
  }
  private placed(snapshot: WorldSnapshot) {
    const out: ItemPlace[] = [];
    for (const item of snapshot.things) {
      const at = item.at;
      if ("person" in at) out.push({ item, hand: at.person });
      else if ("floor" in at) out.push({ item, at: { ...this.deck(at.room, at.floor), y: 0.06, yaw: 0 } });
      else {
        const place = this.places.get(at.place);
        // Closed storage hides what is inside.
        if (!place || place.kind === "storage") continue;
        // The figure in a bed has its quilt over it: the folded plaid is put away meanwhile.
        if (item.kind === "blanket" && snapshot.people.some((p) => p.place === place.id)) continue;
        out.push({ item, at: this.slot(place, at.slot) });
      }
    }
    return out;
  }
}
