// The only file of the host that imports a world (directions/ship). The other host files take
// everything shipboard from here and name only what they use; nothing is added "just in case".
// Not a registry of the world: no list of slices, no lookup by id.

// Bridge and scene
export { readFlightSeconds, linkedCount, portraits } from "../../slices/directions/ship/flight/ui/web";
export { construction, connect, stage, siteFor } from "../../slices/directions/ship/assembly/ui/web";
export type { Site } from "../../slices/directions/ship/assembly/ui/web";

// Rooms, hull plan and docking
export {
  buildOptions,
  builtRooms,
  catalogue,
  latchAt,
  neighboursOf,
  order,
  readPosts,
  resolvePlan,
  rooms,
  sampleHash,
  sampleRooms,
  slideDock,
  togglePassage,
  turnDock,
  withPost,
} from "../../slices/directions/ship/flight/ui/web";
export {
  fits,
  freePorts,
  previewDock,
  chooseConnections,
  portsById,
  resolveJoint,
  restorePlan,
} from "../../slices/directions/ship/flight/ui/web";
export type { Placement } from "../../slices/directions/ship/flight/ui/web";

// Shipyard and decor
export {
  advance,
  budget,
  buildTime,
  isSampleShip,
  keptLocally,
  maxMilestones,
  preview,
  reserve,
  restoreShip,
} from "../../slices/directions/ship/shipyard/ui/web";
export type { Ship } from "../../slices/directions/ship/shipyard/ui/web";
export {
  furnitureMoves,
  maySaveLayout,
  sameLayout,
} from "../../slices/directions/ship/decor/ui/web";

// People
export type { Sailor } from "../../slices/directions/ship/flight/ui/web";
export type { Contact } from "../../slices/directions/ship/flight/ui/web";
export { hasPerson, LIFE_ENDPOINT, LIFE_ID, useLife } from "../../slices/directions/ship/routines/ui/web";

// Panels of the menu are screens: see worldViews.tsx

// First hull on the sign-in path
export {
  extractErrorCode,
  pinDraft,
  readPendingHullDraft,
  writePendingHullDraft,
} from "../../slices/directions/ship/hulls/ui/web";
export type { PendingHullDraft } from "../../slices/directions/ship/hulls/ui/web";
export { HullCatalogError, useOnboardingHulls } from "../../slices/directions/ship/hulls/ui/web";
