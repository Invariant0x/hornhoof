import { LocaleProvider } from "#locale";
import type { FurnitureLayout } from "@contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import {
  CELL_PITCH,
  applyPlacement,
  canonicalizeLayout,
  findValidSpot,
  nudgeItem,
  placedBy,
  resetLayout,
  rotateItem,
  storeItem,
  validateLayout,
} from "../ui/web/model";
import View, { furnishings, placement } from "../ui/web/view";

const pilotSeat = furnishings.find((item) => item.code === 1)!;
const pilotTable = furnishings.find((item) => item.code === 2)!;
const deskTwo = furnishings.find((item) => item.code === 7)!;

describe("decor layout model and public exports", () => {
  test("furnishings catalog and placement helper handle home, override, stored, and gate=140", () => {
    expect(furnishings).toHaveLength(14);
    expect(placement(undefined, pilotSeat)).toEqual({
      code: 1,
      room: 1,
      x: pilotSeat.pivot[0],
      y: pilotSeat.pivot[1],
      turn: 0,
    });

    const moved: FurnitureLayout = {
      rooms: [1, 2],
      items: [
        { code: 1, room: 1, x: 1.0, y: -2.2, turn: 1 },
        { code: 7, room: 2, x: deskTwo.pivot[0], y: deskTwo.pivot[1], turn: 0, hidden: true },
      ],
    };
    expect(placement(moved, pilotSeat)).toEqual({ code: 1, room: 1, x: 1.0, y: -2.2, turn: 1 });
    expect(placement(moved, deskTwo)).toEqual({
      code: 7,
      room: 2,
      x: deskTwo.pivot[0],
      y: deskTwo.pivot[1],
      turn: 0,
      hidden: true,
    });

    // Gate=140 item is hidden whenever room 12 is installed, even with no override or dormant hidden override
    const withMess: FurnitureLayout = { rooms: [1, 12], items: [] };
    expect(placement(withMess, pilotTable).hidden).toBe(true);
    const dormant: FurnitureLayout = {
      rooms: [1, 12],
      items: [{ code: 2, room: 1, x: pilotTable.pivot[0], y: pilotTable.pivot[1], turn: 0, hidden: true }],
    };
    expect(validateLayout(dormant)).toBe("ok");
    expect(placement(dormant, pilotTable).hidden).toBe(true);
    expect(
      validateLayout({
        rooms: [1, 12],
        items: [{ code: 2, room: 1, x: 1.0, y: -2.2, turn: 0 }],
      }),
    ).toBe("gated");
  });

  test("validates bounds, static deck obstacles, door clearance, collisions, and home poses", () => {
    // Home poses remain valid even while initial deck.json includes furniture
    expect(validateLayout({ rooms: [1, 2], items: [] })).toBe("ok");

    // Valid move + 90 deg CCW rotation + transfer to another purchased room
    const spotInRoom2 = findValidSpot({ rooms: [1, 2], items: [] }, pilotSeat, 2, 1);
    expect(spotInRoom2).not.toBeNull();
    expect(validateLayout({ rooms: [1, 2], items: [spotInRoom2!] })).toBe("ok");

    // Rejects wall/bounds, door clearance, collision, and unpurchased room
    expect(
      validateLayout({ rooms: [1], items: [{ code: 1, room: 1, x: 10.0, y: -2.2, turn: 0 }] }),
    ).toBe("bounds");
    expect(
      validateLayout({ rooms: [1], items: [{ code: 1, room: 1, x: -1.0, y: -0.7, turn: 0 }] }),
    ).toBe("door");
    expect(
      validateLayout({
        rooms: [1],
        items: [
          { code: 1, room: 1, x: 1.0, y: -2.2, turn: 0 },
          { code: 2, room: 1, x: 1.2, y: -2.2, turn: 0 },
        ],
      }),
    ).toBe("collision");
    expect(
      validateLayout({ rooms: [1], items: [{ code: 7, room: 1, x: 1.0, y: -2.2, turn: 0 }] }),
    ).toBe("unpurchased");
  });

  test("invalid edits never commit and returning to home pose removes the override", () => {
    const base: FurnitureLayout = { rooms: [1], items: [] };
    const moved = applyPlacement(base, { code: 1, room: 1, x: 1.0, y: -2.2, turn: 0 });
    expect(moved.reason).toBe("ok");
    expect(moved.layout.items).toHaveLength(1);

    const nudged = nudgeItem(moved.layout, 1, CELL_PITCH, 0);
    expect(nudged.reason).toBe("ok");
    expect(nudged.layout.items[0]!.x).toBe(1.1);

    const rotated = rotateItem(nudged.layout, 1, 1);
    expect(rotated.reason).toBe("ok");
    expect(rotated.layout.items[0]!.turn).toBe(1);

    // Invalid position leaves layout untouched
    const blocked = applyPlacement(rotated.layout, { code: 1, room: 1, x: -1.0, y: -0.7, turn: 0 });
    expect(blocked.reason).toBe("door");
    expect(blocked.layout).toBe(rotated.layout);

    // Returning to home pose drops the override cleanly
    const returned = applyPlacement(rotated.layout, {
      code: 1,
      room: 1,
      x: pilotSeat.pivot[0],
      y: pilotSeat.pivot[1],
      turn: 0,
    });
    expect(returned.reason).toBe("ok");
    expect(returned.layout.items).toEqual([]);
  });

  test("store keeps source geometry, recovery needs no extra purchase, and reset clears all overrides", () => {
    const moved = applyPlacement({ rooms: [1, 2], items: [] }, { code: 1, room: 2, x: 3.8, y: -8.8, turn: 2 });
    expect(moved.reason).toBe("ok");

    const stored = storeItem(moved.layout, 1);
    expect(stored.items).toEqual([
      {
        code: 1,
        room: 1,
        x: pilotSeat.pivot[0],
        y: pilotSeat.pivot[1],
        turn: 0,
        hidden: true,
      },
    ]);

    const recoveredSpot = findValidSpot(stored, pilotSeat, 1, 0);
    expect(recoveredSpot).not.toBeNull();
    const recovered = applyPlacement(stored, recoveredSpot!);
    expect(recovered.reason).toBe("ok");
    expect(recovered.layout.items).toEqual([]);

    const dormantCanonical = canonicalizeLayout([1, 12], {
      rooms: [1, 12],
      items: [{ code: 2, room: 1, x: pilotTable.pivot[0], y: pilotTable.pivot[1], turn: 0, hidden: true }],
    });
    expect(dormantCanonical.items).toHaveLength(1);
    expect(resetLayout(dormantCanonical.rooms)).toEqual({ rooms: [1, 12], items: [] });
  });
});

describe("decor View rendering", () => {
  test("handles empty rooms gracefully and renders localized SVG plan and gallery in EN/RU/pt-BR", () => {
    const emptyHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View />
      </LocaleProvider>,
    );
    expect(emptyHtml).toContain("No compartments available for layout editing.");

    const rooms = [
      { id: 1, name: "Cockpit" },
      { id: 2, name: "Operations" },
    ];
    const enHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View rooms={rooms} />
      </LocaleProvider>,
    );
    expect(enHtml).toContain("<svg");
    expect(enHtml).toContain("Pilot Seat");
    expect(enHtml).toContain("Cockpit Table");
    expect(enHtml).toContain("Workstation 1");
    expect(enHtml).toContain("Original position");
    expect(enHtml).not.toContain("Home pose");
    expect(enHtml).toContain("<title>Pilot Seat</title>");
    expect(enHtml).not.toContain("<text");
    expect(enHtml).toContain("Rotate 90°");
    expect(enHtml).toContain("Save");

    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View rooms={rooms} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Расстановка оборудования");
    expect(ruHtml).toContain("Кресло пилота");
    expect(ruHtml).toContain("Исходное положение");

    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <View rooms={rooms} />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("Layout de Equipamentos");
    expect(ptHtml).toContain("Assento do Piloto");
  });

  test("hides gate=140 furnishings when mess hall (12) is installed and locks edits when paused", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View
          rooms={[
            { id: 1, name: "Cockpit" },
            { id: 12, name: "Mess Hall" },
          ]}
          paused
        />
      </LocaleProvider>,
    );
    expect(html).toContain("Pilot Seat");
    expect(html).not.toContain("Cockpit Table");
    expect(html).toContain("Ship is paused.");
    expect(html).toContain("disabled");
  });
});

describe("decor crew layer", () => {
  const signed: FurnitureLayout = {
    rooms: [1, 2],
    items: [{ code: 1, room: 1, x: 1.0, y: -2.2, turn: 1, by: "mia" } as FurnitureLayout["items"][number]],
  };

  test("by survives canonicalize and placement lookup", () => {
    const canon = canonicalizeLayout([1, 2], signed);
    expect(placedBy(canon.items[0])).toBe("mia");
    expect(placedBy(placement(canon, pilotSeat))).toBe("mia");
  });

  test("untouched crew item stays signed, an edited one becomes the captain's", () => {
    const canon = canonicalizeLayout([1, 2], signed);
    const same = applyPlacement(canon, placement(canon, pilotSeat));
    expect(same.reason).toBe("ok");
    expect(placedBy(same.layout.items[0])).toBe("mia");
    const moved = nudgeItem(canon, 1, 0.1, 0);
    expect(moved.reason).toBe("ok");
    expect(placedBy(moved.layout.items[0])).toBeUndefined();
    expect(placedBy(rotateItem(canon, 1).layout.items[0])).toBeUndefined();
    expect(placedBy(storeItem(canon, 1).items[0])).toBeUndefined();
  });

  test("editor marks crew-moved items with the crew name", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View rooms={[{ id: 1, name: "Мостик" }, { id: 2, name: "Каюта" }]} initial={signed} crew={{ mia: "Мия" }} />
      </LocaleProvider>,
    );
    expect(html).toContain("Переставил экипаж: Мия");
  });
});
