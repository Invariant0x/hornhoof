import rules from "../../../../shipyard/contract/keel.json";
import type { Port } from "./docking";
import { intersects, precise, type Rect } from "./footprint";
import { tr } from "./labels";

export const homeX = rules.home[0]!;
const homeY = rules.home[1]!;
export const firstStation = precise(rules.start + rules.crossing);
export const lastStation = precise(rules.stern - rules.crossing);
export const onRun = (station: number) => station >= firstStation && station <= lastStation;
export const middle = (rules.start + rules.stern) / 2;

const hold = rules.stern + rules.sleeve;
const cabin = rules.cabin.w / 2;
export const fixedRooms: Rect[] = [
  [homeX - cabin, homeY - rules.cabin.d / 2, homeX + cabin, homeY + rules.cabin.d / 2],
  [homeX - hold - rules.hold.w, homeY - rules.hold.d / 2, homeX - hold, homeY + rules.hold.d / 2],
];

// Only the centreline continues through the short sleeves into the cabin and hold.
const lanes = rules.passages.map(({ id, offset }) => {
  const y = homeY + offset;
  const x0 = homeX - (offset ? rules.stern : hold);
  const x1 = homeX - (offset ? rules.start : cabin);
  const box: Rect = [x0, y - rules.lane, x1, y + rules.lane];
  return { id, offset, y, box };
});

// Movement measures the two most distant walkable edges in world Z.
// Round each floor separately, including a candidate not yet installed.
const pathLow = Math.min(...lanes.map(({ y }) => -y)) - rules.pathHalf;
const pathHigh = Math.max(...lanes.map(({ y }) => -y)) + rules.pathHalf;

export function floorSpan(occupied: readonly Rect[], candidate: Rect) {
  let low = pathLow, high = pathHigh;
  for (const [, y0, , y1] of [...occupied, candidate]) {
    low = Math.min(low, precise(-y1 + rules.floorInset));
    high = Math.max(high, precise(-y0 - rules.floorInset));
  }
  return precise(high - low);
}

export const passageWalls = lanes.flatMap(({ id, y, offset }) => [1, -1].map((sign) => ({
  id, offset, sign, key: id + (sign > 0 ? ".p" : ".s"), y: y + sign * rules.face,
})));
type PassageWall = (typeof passageWalls)[number];

export const isPassage = (id: number) => lanes.some((lane) => lane.id === id);
export const passageWall = (key: string) => passageWalls.find((wall) => wall.key === key);

export const endPorts: Port[] = lanes.filter(({ offset }) => offset).flatMap(({ id, y, box }) => [
  { id, key: id + ".0", direction: 0, point: [box[2], y] },
  { id, key: id + ".2", direction: 2, point: [box[0], y] },
]);

export function endLabel({ id, direction }: Port) {
  const port = lanes.find((lane) => lane.id === id)!.offset > 0;
  if (port) return direction === 0 ? tr("Левый · к носу") : tr("Левый · к корме");
  return direction === 0 ? tr("Правый · к носу") : tr("Правый · к корме");
}

export function wallLabel({ offset, sign }: PassageWall) {
  if (offset === 0) return sign > 0 ? tr("Центр · влево") : tr("Центр · вправо");
  if (offset > 0) return sign > 0 ? tr("Левый · наружу") : tr("Левый · внутрь");
  return sign > 0 ? tr("Правый · внутрь") : tr("Правый · наружу");
}

export function passageName(id: number) {
  if (id === rules.hold.id) return tr("Склад криокапсул");
  const lane = lanes.find((p) => p.id === id);
  if (lane) {
    if (lane.offset === 0) return tr("Центральный переход");
    return lane.offset > 0 ? tr("Левый коридор") : tr("Правый коридор");
  }
  const cross = rules.crossings.find((c) => c.id === id);
  if (cross) return cross.station < middle ? tr("Носовой переход") : tr("Кормовой переход");
}

export function passageHatch(wall: PassageWall, station: number): Port {
  return {
    key: wall.key, id: wall.id, direction: wall.sign > 0 ? 1 : 3,
    point: [homeX - station, wall.y],
  };
}

export function nearestWall(y: number) {
  return passageWalls.reduce((best, wall) =>
    Math.abs(y - wall.y) < Math.abs(y - best.y) ? wall : best);
}

// Each crossing meets the two longitudinal lanes at right angles. Its
// reservation ends at their axes so the outward faces remain available.
export const crossbars = rules.crossings.map(({ station, to }): Rect => {
  const y = lanes.find((lane) => lane.id === to)!.y;
  const x = homeX - station;
  return [x - rules.lane, Math.min(y, homeY), x + rules.lane, Math.max(y, homeY)];
});

// The wall centre fixes the position along a run. A crossbar is only
// available in the space between the two longitudinal clearances.
export function projectedPorts(x: number, y: number) {
  const station = homeX - x;
  const available = onRun(station) ? passageWalls.map((wall) => passageHatch(wall, station)) : [];
  const clearance = rules.face + rules.sleeve + rules.floorInset + rules.pathHalf - 1e-6;
  rules.crossings.forEach(({ id, station }, i) => {
    const [, lo, , hi] = crossbars[i]!;
    if (y < lo + clearance || y > hi - clearance) return;
    const axis = homeX - station;
    available.push(
      { id, key: id + ".0", direction: 0, point: [axis + rules.face, y] },
      { id, key: id + ".2", direction: 2, point: [axis - rules.face, y] },
    );
  });
  return available;
}

export function acrossPassage(box: Rect, parent?: number) {
  const extra = rules.crossings.some((c) => c.id === parent) ? 1e-6 : 0;
  return lanes.some((lane) => lane.id !== parent && intersects(lane.box, box, rules.touch + extra)) ||
    crossbars.some((cross, i) => rules.crossings[i]!.id !== parent && intersects(cross, box, rules.touch));
}
