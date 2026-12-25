import type { LifeTraits } from "@contract";
import type { PersonBiography, PersonProgress } from "./life";

/** What the scene is given of the life aboard. It says what is so, never how it looks: no clip names, no figures. */
export type WorldSnapshot = {
  revision: number;
  /** Seconds of the ship's active time; `since` and `until` below are on this clock. */
  seconds: number;
  paused: boolean;
  /** Whether the crew has moments of its own between work. */
  alive: boolean;
  people: WorldPerson[];
  things: WorldThing[];
  places: WorldPlace[];
  events: WorldEvent[];
  /** The captain's general muster in force: everybody leaves `rooms` for `safe`. */
  alarm?: { id: number; rooms: number[]; safe?: number; reason: string; by: string };
};

export type WorldPerson = {
  id: string;
  name: string;
  traits: LifeTraits;
  biography?: PersonBiography;
  progress?: PersonProgress;
  room: number;
  /** Metres in the frame of the compartment as it was drawn; the scene turns and moves it with the built one. */
  at: [number, number];
  /** Radians in the same frame. */
  facing: number;
  /** The place they use, if any: a seat, a bed, a counter. */
  place?: string;
  /** A key of `poses.json`. A scene that lacks one shows the nearest it has. */
  pose: string;
  holding?: string;
  /** Their own words, in the crew's language: what they are doing, and how (tired, cheerful, in a hurry). */
  doing: string;
  manner?: string;
  /** Who they are with, by their own decision. */
  with: string[];
  /** The task they work on now; it is from the board, not from their words. */
  work?: { id: string; title: string };
  step?: WorldStep;
  /** The captain asked them to stay where they are. */
  held?: boolean;
};

export type WorldStep = {
  kind: "go" | "take" | "put" | "give" | "pose" | "move" | "wear";
  since: number;
  until: number;
  /** Where a "go" ends. The scene finds the way round the furniture itself and arrives by `until`. */
  end?: { room: number; at: [number, number] };
  thing?: string;
  place?: string;
  to?: string;
};

export type WorldThing = {
  id: string;
  kind: string;
  owner?: string;
  /** A short word written by whoever used it last: "full of tea", "washed". */
  state?: string;
  at: { place: string; slot: number } | { person: string } | { room: number; floor: [number, number] };
};

export type WorldPlace = {
  id: string;
  room: number;
  kind: "seat" | "bed" | "surface" | "storage" | "wall" | "window" | "door";
  at: [number, number, number];
  facing?: number;
  /** Where a person stands to use it. */
  approach: [number, number];
  slots?: [number, number, number][];
};

export type WorldEvent = { at: number; who: string; key: string; params?: Record<string, string | number>; text?: string };
