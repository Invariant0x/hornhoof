import { expect, test } from "vitest";
import { freePorts } from "../ui/web/bridge/docking";
import { order, resolvePlan } from "../ui/web/bridge/plan";
import { buildOptions, builtRooms, catalogue, latchAt, slideDock, togglePassage, turnDock } from "../ui/web/bridge/yard";

const plan = resolvePlan(1);
const ports = freePorts(plan);

test("the catalogue lists every room in build order and the built ones are those of the plan", () => {
  expect(catalogue.map((r) => r.id)).toEqual([...order]);
  expect(builtRooms(plan).map((r) => r.id)).toEqual(catalogue.filter((r) => plan.ids.includes(r.id)).map((r) => r.id));
});

test("build options cover exactly the rooms not yet built; compatible ones have a place to dock", () => {
  const { options, compatible } = buildOptions(plan, ports);
  expect([...options.keys()].sort()).toEqual(order.filter((id) => !plan.ids.includes(id)).sort());
  for (const id of compatible) expect(options.get(id)!.length).toBeGreaterThan(0);
});

test("latching an unknown outlet changes nothing, a known one clears the skipped passages", () => {
  const { options, compatible } = buildOptions(plan, ports);
  const id = compatible[0]!;
  const choices = options.get(id)!;
  const skipped = new Set(["x"]);
  expect(latchAt(choices, "nope", plan, ports, skipped)).toBeUndefined();
  expect(skipped.size).toBe(1);
  const docked = latchAt(choices, choices[0]!.out.key, plan, ports, skipped)!;
  expect(docked.room.id).toBe(id);
  expect(skipped.size).toBe(0);
});

test("sliding, turning and toggling a passage produce a dock for the same room", () => {
  const { options, compatible } = buildOptions(plan, ports);
  const draft = options.get(compatible[0]!)![0]!;
  const skipped = new Set<string>();
  expect(slideDock(plan, draft, draft.joint.gap, skipped, ports)).toBe(draft);
  expect(turnDock(plan, draft, skipped, ports).room.id).toBe(draft.room.id);
  expect(togglePassage(draft, skipped, "no-such-outlet")).toBeUndefined();
});

test("sample addresses: #cabin is one room, #<n> the linked count, anything else is not a sample", async () => {
  const { sampleHash, sampleRooms } = await import("../ui/web/bridge/yard");
  expect(sampleHash("#cabin")).toBe(true);
  expect(sampleHash("#12")).toBe(true);
  expect(sampleHash("#welcome")).toBe(false);
  expect(sampleHash("")).toBe(false);
  expect(sampleRooms("#cabin", () => 9)).toBe(1);
  expect(sampleRooms("#4", () => 9)).toBe(9);
  expect(sampleRooms("#0", () => 0)).toBe(0);
  expect(sampleRooms("#welcome", () => 9)).toBeUndefined();
});
