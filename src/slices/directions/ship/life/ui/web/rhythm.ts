// The renderer supplies real, unpaused seconds. Only the ship clock and the
// timetable accelerate. Footsteps, waking up and other gestures stay 1:1.
export const SHIP_START_SECONDS = 7 * 3600;
export const SHIP_TIME_SCALE = 6;
export const SLEEP_SECONDS = (8 * 3600) / SHIP_TIME_SCALE;
export const roles = ["mira", "tech", "diner", "cook", "botanist", "engineer"] as const;
export type Role = (typeof roles)[number];

export function shipClock(time: number) {
  const elapsed = SHIP_START_SECONDS + Math.floor(Math.max(0, time) * SHIP_TIME_SCALE);
  return {
    day: Math.floor(elapsed / 86400) + 1,
    hour: Math.floor(elapsed / 3600) % 24,
    minute: Math.floor(elapsed / 60) % 60,
    second: elapsed % 60,
  };
}

// Staggering the watches lets the two starter crewmates share the single
// emergency mat and avoids a simultaneous queue at the galley.
const wake: Record<Role, number> = {
  mira: 20 * 60 + 10,
  tech: 8 * 60 + 45,
  diner: 6 * 60 + 35,
  cook: 7 * 60 + 30,
  botanist: 18 * 60 + 45,
  engineer: 5 * 60 + 45,
};
// Minutes since the character woke. A walk is a trip to one destination,
// followed by a visit, not a loop between tables.
const timetable = [
  [25, "rest"],
  [55, "breakfast"],
  [130, "rest"],
  [158, "walk"],
  [196, "rest"],
  [222, "tea"],
  [304, "rest"],
  [335, "walk"],
  [375, "lunch"],
  [510, "rest"],
  [545, "walk"],
  [635, "rest"],
  [665, "tea"],
  [711, "rest"],
  [760, "walk"],
  [800, "dinner"],
  [895, "rest"],
  [921, "walk"],
  [960, "rest"],
  [1440, "sleep"],
] as const;
export type Activity = (typeof timetable)[number][1];
export type Period = { activity: Activity; end: number; index: number };
export function routine(role: Role, time: number): Period {
  const now = SHIP_START_SECONDS + time * SHIP_TIME_SCALE;
  const phase = (now - wake[role] * 60 + 86400) % 86400;
  const index = timetable.findIndex(([until]) => until * 60 > phase);
  const [until, activity] = timetable[index]!;
  return { activity, index, end: time + (until * 60 - phase) / SHIP_TIME_SCALE };
}
