// The only file of the host that imports a world (worlds/ship). The other host files take
// everything shipboard from here and name only what they use; nothing is added "just in case".
// Not a registry of the world: no list of slices, no lookup by id.

// Bridge and scene
export { Bridge, readFlightSeconds, linkedCount, portraits } from "../../slices/flight/ui/web";
export { default as Sound } from "../../slices/sound/ui/web/view";
export { construction, connect, stage, siteFor } from "../../slices/assembly/ui/web";
export type { Site } from "../../slices/assembly/ui/web";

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
} from "../../slices/flight/ui/web";
export {
  fits,
  freePorts,
  previewDock,
  chooseConnections,
  portsById,
  resolveJoint,
  restorePlan,
} from "../../slices/flight/ui/web";
export type { Placement } from "../../slices/flight/ui/web";

// Shipyard and decor
export { default as Yard } from "../../slices/shipyard/ui/web";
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
} from "../../slices/shipyard/ui/web";
export type { Ship } from "../../slices/shipyard/ui/web";
export { default as Decor } from "../../slices/decor/ui/web";
export {
  furnitureMoves,
  maySaveLayout,
  sameLayout,
} from "../../slices/decor/ui/web";

// People
export { people } from "../../slices/life/ui/web";
export type { Sailor } from "../../slices/flight/ui/web";
export type { Contact } from "../../slices/flight/ui/web";
export { default as Life } from "../../slices/routines/ui/web/view";
/** The public ID of the routines slice, which its view needs to name its own record. */
export const LIFE_ID = "worlds/ship/routines";

// Panels of the menu
export { default as Signals } from "../../slices/signals/ui/web/view";
export { default as Pathfinding } from "../../slices/pathfinding/ui/web/view";
export { default as Hulls } from "../../slices/hulls/ui/web";
export { default as Ark } from "../../slices/ark/ui/web/view";
export { default as Awakening } from "../../slices/awakening/ui/web/view";

// First hull on the sign-in path
export {
  extractErrorCode,
  pinDraft,
  readPendingHullDraft,
  writePendingHullDraft,
} from "../../slices/hulls/ui/web";
export type { PendingHullDraft } from "../../slices/hulls/ui/web";
export {
  HullCatalogError,
  HullIntegrityBanner,
  HullPinGate,
  useOnboardingHulls,
} from "../../slices/hulls/ui/web";
