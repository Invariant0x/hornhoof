import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { describe, lockReason } from "../ui/web/catalog";
import { advance, buildTime, reserve, spent, type Joint, type Ship } from "../ui/web/order";
import { restoreShip } from "../ui/web/restore";
import { firstItem, itemIssue, placeItem, type Item } from "../ui/web/items";
import { ItemShop, matchesItem } from "../ui/web/shop";
import View from "../ui/web/view";
import { specialties } from "../ui/web/builder";
import plan from "../contract/plan.json";

const joint: Joint = { id: 3, parent: "0.p", entry: "3.3", station: 48, w: 30, d: 9, gap: 0 };
const room = { id: 3, x: -43.7955, y: 2.22, w: 30, d: 9 };
const aboard: Ship = { ids: [1, 3], joints: [joint], credits: 7 };
const table: Item = { id: 1, room: 3, kind: "table", x: -43, y: 2, turn: 0 };
const cup: Item = { id: 2, room: 3, kind: "cup", x: -42.8, y: 2.1, turn: 0 };

const rooms = plan.rooms.map(({ id, en }) => ({ id, name: en }));

test("the fitted yard opens directly to every specialty with zero materials and no extra step", () => {
  const html = renderToStaticMarkup(<View rooms={rooms} built={[1]} available={rooms.slice(1).map((r) => r.id)} credits={0} fitted
    onBuild={() => {}} items={{ owned: [], order: () => {} }} />);
  for (const label of ["Find module", "Command", "Medical", "Items", "Aboard"]) expect(html).toContain(label);
  for (const label of ["Width, m", "Choose department", "Preview ", "Need ", "Selected module"])
    expect(html).not.toContain(label);
  for (const room of rooms.slice(1)) expect(html).toContain('aria-label="' + room.name + '"');
  expect(html).not.toContain('aria-label="Cockpit"');
  expect(html).not.toContain("disabled=");
  expect(html.match(/background-position:/g)).toHaveLength(25);
});

test("a full hull explains the unavailable preview while preserving images and search", () => {
  const html = renderToStaticMarkup(<View rooms={rooms} built={[1]} available={[]} credits={500} fitted onBuild={() => {}} />);
  expect(html).toContain("No free space for another compartment.");
  expect(html).toContain("Find module");
  expect(html.match(/background-position:/g)).toHaveLength(25);
  expect(html.match(/disabled=""/g)).toHaveLength(25);
});

test("department and search narrow the gallery without selecting a specialty", () => {
  const ids = (group: string, query: string) => specialties(rooms, group, query).map((item) => item.room.id);
  expect(ids("Command", "meeting hall")).toEqual([3]);
  expect(ids("Medical", "meeting hall")).toEqual([]);
  expect(ids("", "CRYO room")).toEqual([16]);
  expect(ids("", "03")).toEqual([3]);
});

test("the ship quotes the final floor and charges only after confirmation", () => {
  expect(describe(3, [], joint).price).toBe(74);
  expect(describe(3, [], { w: 5.4, d: 5 }).price).toBe(60);
  expect(lockReason(3, [1], [3], 73, joint)?.text).toBe("Need 1 material");
  const low = { ids: [1], credits: 73 };
  expect(reserve(low, 3, [3], joint)).toBe(low);
  const start = { ids: [1], credits: 74 };
  expect(reserve(start, 3, [3], { ...joint, w: undefined })).toBe(start);
  const order = reserve(start, 3, [3], joint);
  expect(order.credits).toBe(0);
  expect(spent(advance(order, buildTime))).toBe(74);
});

test("the first items visit offers browsing and a path back to the gallery", () => {
  const shop = renderToStaticMarkup(<ItemShop stock={{ owned: [], order: () => {} }} rooms={[]} credits={0} back={() => {}} />);
  for (const label of ["Find an item", "Furniture", "Equipment", "Cup", "Build a compartment first", "View compartments"])
    expect(shop).toContain(label);
  expect(shop).not.toContain(" · Place");
  expect(matchesItem("table", "Все", "tables")).toBe(true);
  expect(matchesItem("seat", "Мебель", "Chairs")).toBe(true);
  expect(matchesItem("cup", "Быт", "mugs")).toBe(true);
  expect(matchesItem("cup", "Мебель", "cup")).toBe(false);
});

test("shop refuses equipment without a starting position but permits it on a larger floor", () => {
  const shop = (size: number) => renderToStaticMarkup(
    <ItemShop stock={{ owned: [], floors: [{ ...room, w: size, d: size }], order: () => {} }}
      rooms={[{ id: room.id, name: "Council" }]} credits={5} />,
  );
  expect(shop(3.7)).toMatch(/disabled="" aria-label="Cryopod · No space"/);
  expect(shop(6)).toContain('aria-label="Cryopod · Place"');
});

test("paid furniture leaves doors clear, cups travel with their table and survive another build", () => {
  expect(firstItem([], "cup", room)).toBeUndefined();
  expect(firstItem([], "bed", room)).toBeDefined();
  expect(itemIssue([], { ...table, x: room.x, y: room.y + 3.9 }, [room])).toMatch(/wall/i);
  expect(itemIssue([], { ...table, x: room.x, y: room.y + 3.5 }, [room])).toMatch(/hatch/i);
  const empty = { ...aboard, credits: 0 };
  expect(placeItem(empty, table, [room])).toBe(empty);
  const bought = placeItem(aboard, table, [room]);
  expect(bought.credits).toBe(5);
  expect(firstItem(bought.items!, "cup", room)?.x).toBe(table.x);
  const serving = placeItem(bought, cup, [room]);
  const shifted = placeItem(serving, { ...table, x: -45, turn: 1 }, [room]);
  expect(shifted.credits).toBe(4);
  expect(shifted.items?.[1]?.x).toBeCloseTo(-45.1);
  expect(shifted.items?.[1]?.y).toBeCloseTo(2.2);
  expect(spent(shifted)).toBe(77);
  const second = { id: 10, parent: "0.s", entry: "10.1", station: 48, w: 6, d: 4.5, gap: 0 };
  const order = reserve(shifted, 10, [10], second);
  const restored = restoreShip(JSON.parse(JSON.stringify(order)), {
    restorePlan: (ids) => ({ ids, rooms: [room] }),
    resolveJoint: (_, j) => ({ room: { id: j.id }, joint: j }),
    firstFit: () => undefined,
  })!;
  expect(restored.credits).toBe(1);
  expect(restored.job?.joint).toEqual(second);
  expect(advance(restored, buildTime).items).toEqual(shifted.items);
});

test("a removed local hatch frees only that approach after the room turns", () => {
  const floor = { id: 10, x: -38.0455, y: 2.72, w: 4.5, d: 6, turn: 1, closed: [0] };
  const seat: Item = { id: 1, kind: "seat", room: 10, x: floor.x, y: 5.02, turn: 0 };
  expect(itemIssue([], seat, [floor])).toBeUndefined();
  expect(itemIssue([], seat, [{ ...floor, closed: [] }])).toMatch(/hatch/i);
  expect(itemIssue([], { ...seat, y: 0.42 }, [floor])).toMatch(/hatch/i);
  expect(itemIssue([], { ...seat, x: -36.4455, y: floor.y }, [floor])).toMatch(/hatch/i);
  expect(itemIssue([], { ...seat, y: 5.4 }, [floor])).toMatch(/wall/i);
  const placed = placeItem({ ids: [1, 10], credits: 1 }, seat, [floor]);
  expect(placed.items).toEqual([seat]);
  expect(placed.credits).toBe(0);
});

test("a wide object must clear both opposite hatches unless both walls are sealed", () => {
  const floor = { id: 3, x: 0, y: 0, w: 3.7, d: 5, turn: 3, closed: [1] };
  const bed: Item = { id: 1, kind: "bed", room: 3, x: 0, y: 0, turn: 0 };
  expect(itemIssue([], bed, [floor])).toMatch(/hatch/i);
  expect(itemIssue([], bed, [{ ...floor, closed: [1, 3] }])).toBeUndefined();
});

test("the same paid joint survives a reload on either wall of each longitudinal passage", () => {
  for (const parent of ["0.p", "0.s", "29.p", "29.s", "30.p", "30.s"]) {
    const chosen: Joint = {
      id: 10, parent, entry: parent.endsWith("p") ? "10.3" : "10.1", station: 42.25, w: 6, d: 4.5, gap: 0,
    };
    const order = reserve({ ids: [1], credits: 3 }, 10, [10], chosen);
    expect(order.credits).toBe(0);
    const reloaded = restoreShip(JSON.parse(JSON.stringify(order)), {
      restorePlan: (ids) => ({ ids }),
      resolveJoint: (_, j) => ({ room: { id: j.id }, joint: j }),
      firstFit: () => undefined,
    })!;
    expect(reloaded.job?.joint).toEqual(chosen);
    const installed = advance(reloaded, buildTime);
    expect(installed.ids).toEqual([1, 10]);
    expect(installed.joints).toEqual([chosen]);
    expect(spent(installed)).toBe(3);
  }
});

test("neither crossings nor the stern hold can be selected as a passage wall", () => {
  const ship = { ids: [1], credits: 100 };
  for (const parent of ["28.p", "31.p", "32.s", "33.p", "34.s", "029.s", "29.1", "29.P"]) {
    expect(reserve(ship, 3, [3], { ...joint, parent })).toBe(ship);
  }
  for (const station of [undefined, Number.NaN, 8.18, 90.84]) {
    expect(reserve(ship, 3, [3], { ...joint, parent: "30.s", station })).toBe(ship);
  }
});

test("one room retains its selected passages and sealed wall across reservation and reload", () => {
  const hall: Joint = {
    id: 3, parent: "29.s", entry: "3.1", station: 14, w: 6, d: 11.82, gap: 0, closed: [2],
    connections: [{ parent: "0.p", entry: "3.3" }, { parent: "31.2", entry: "3.0" }],
  };
  const pending = reserve({ ids: [1], credits: 63 }, 3, [3], hall);
  expect(pending.credits).toBe(0);
  expect(spent(pending)).toBe(63);
  const resumed = restoreShip(JSON.parse(JSON.stringify(pending)), {
    restorePlan: (ids) => ({ ids }),
    resolveJoint: (_, chosen) => ({ room: { id: chosen.id }, joint: chosen }),
    firstFit: () => undefined,
  })!;
  expect(resumed.job?.joint).toEqual(hall);
  const fitted = advance(resumed, buildTime);
  expect(fitted.ids).toEqual([1, 3]);
  expect(fitted.joints).toEqual([hall]);
  expect(spent(fitted)).toBe(spent(pending));
});

test("end ports use the room order path without a station", () => {
  for (const parent of ["29.0", "29.2", "30.0", "30.2"]) {
    const hull = { ids: [1], credits: 3 };
    const end = { id: 10, parent, entry: parent.endsWith(".0") ? "10.2" : "10.0", w: 6, d: 4.5, gap: 0 };
    expect(reserve(hull, 10, [10], { ...end, station: 20 })).toBe(hull);
    expect(advance(reserve(hull, 10, [10], end), buildTime).joints).toEqual([end]);
  }
});
