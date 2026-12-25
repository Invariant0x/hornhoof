// What a figure is given, and all it is given. It says what is so: how a person looks and moves
// while being so is the figure's own business. New graphics implement this beside today's figures.
import type { Waypoint } from "./routes";
import type { Placement, Point } from "./placement";

/** The keys of routines/contract/poses.json. A figure without one shows the nearest it has. */
export type Pose = "stand" | "lean" | "crouch" | "sit" | "sit-floor" | "lie" | "lie-floor";

/** The seat or bed a pose rests on, from the world's place. Coordinates of the compartment as drawn. */
export type Support = {
  kind: "seat" | "bed";
  place: string;
  x: number;
  /** Height of the cushion or mattress over the deck. */
  y: number;
  z: number;
  facing: number;
  approach: Point;
};

export type FigureState = {
  id: string;
  room: number;
  /** Turns and moves coordinates of the drawn compartment onto the built one. */
  frame: Placement;
  /** Deck metres and radians. While walking the way says where they are instead. */
  position: Point;
  facing: number;
  pose: Pose;
  /** 0 to 1: how far into the pose, while the world's step into it (or out of it) lasts. */
  settled: number;
  support?: Support;
  /** A walk: the way in deck metres, how long it takes, how far into it and how fast. */
  walk?: { path: Waypoint[]; seconds: number; elapsed: number; speed: number };
  /** The thing in hand. The world does not say which hand: the figure chooses by the thing. */
  holding?: { id: string; kind: string };
  /** Hands busy: taking, putting or giving at this height over the deck. */
  reaching?: number;
  /** A board task is being worked on. */
  working: boolean;
  /** The person's own words. */
  doing: string;
  manner?: string;
};
