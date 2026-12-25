// Snapshots written by hand, and today's figures over them.
import * as T from "three";
import type { WorldPerson, WorldPlace, WorldSnapshot, WorldThing } from "../../routines/contract/world";
import { people } from "../ui/web/crew";
import type { Layout } from "../ui/web/routes";

export const cabin: Layout = {
  starter01: true,
  rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }],
  links: [],
};
/** Deck metres of the unturned cabin, as the compartment frame the snapshot speaks in. */
export const own = (x: number, z: number): [number, number] => [x, -z];

export function person(id: string, x: number, z: number, more: Partial<WorldPerson> = {}): WorldPerson {
  const traits = {
    patience: 3,
    tidiness: 3,
    sociability: 3,
    chronotype: "even" as const,
    drink: "tea" as const,
    habits: [],
  };
  return { id, name: id, traits: traits as WorldPerson["traits"], room: 1, at: own(x, z), facing: 0, pose: "stand", doing: "", with: [], ...more };
}
export function place(id: string, kind: WorldPlace["kind"], x: number, z: number, top: number, more: Partial<WorldPlace> = {}): WorldPlace {
  return { id, room: 1, kind, at: [x, -z, top], approach: own(x, z), ...more };
}
export function world(people: WorldPerson[], more: Partial<WorldSnapshot> = {}): WorldSnapshot {
  return { revision: 1, seconds: 0, paused: false, alive: true, people, things: [], places: [], events: [], ...more };
}
export const thing = (id: string, kind: string, at: WorldThing["at"]): WorldThing => ({ id, kind, at });
/** A walk along the deck that starts when the snapshot does. */
export const go = (x: number, z: number, seconds: number, room = 1) => ({
  kind: "go" as const,
  since: 0,
  until: seconds,
  end: { room, at: own(x, z) },
});

export function crew(layout: Layout = cabin) {
  const scene = new T.Group();
  const team = people(scene);
  team.configure(new Set(layout.rooms.map((room) => room.id)), layout);
  return Object.assign(team, { scene });
}
export const costume = (actor: T.Group) =>
  actor.children.find((child) => child instanceof T.SkinnedMesh) as T.SkinnedMesh;
