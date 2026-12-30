export { default as Bridge } from "./bridge/Bridge";
export { readFlightSeconds } from "./bridge/Console";
export { linkedCount } from "./bridge/HullPicker";
export { default as portraits } from "./assets/models/portraits.webp";
export { neighboursOf, order, resolvePlan, rooms } from "./bridge/plan";
export { builtRooms, useDock, buildOptions, catalogue, sampleHash, sampleRooms, latchAt, slideDock, togglePassage, turnDock } from "./bridge/yard";
export {
  fits,
  freePorts,
  previewDock,
  chooseConnections,
  portsById,
  resolveJoint,
  restorePlan,
} from "./bridge/docking";
export type { Placement } from "./bridge/docking";
export { fitDock, type FitChange } from "./bridge/fitDock";
export type { Sailor } from "./bridge/orbit";
export type { Contact } from "./bridge/communications";

// For stack/art/keel (model catalogue): scene code and model assets.
export { surface } from "./bridge/surface";
export { commandChart, partition } from "./bridge/assembly";
export { instruments } from "./bridge/instruments";
export { standaloneAssets } from "./bridge/standalone";
export { batchSurfaces } from "./bridge/pilot/coatings";
export { installSection } from "./bridge/pilot/section";
export { pilotLamps } from "./bridge/pilot/lamps";
