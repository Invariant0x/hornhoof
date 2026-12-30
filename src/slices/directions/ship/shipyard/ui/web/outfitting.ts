import { useState } from "react";
import keel from "../../contract/keel.json";
import { firstItem, itemName, itemIssue, placeItem, type Item, type ItemKind, type ItemRoom } from "./items";
import { hasSpine, type Ship } from "./order";

/** A stored joint owns the layout. Wait for a selected pack before making
 * the first offer, so no classic joint can slip into a fitted plan. */
export function useRoomSize(ship: Ship, scene?: { version?: string }) {
  // A scene with a version is the ship of the world: a new one is fitted.
  const enabled = !!scene?.version && hasSpine(ship, true);
  return {
    loading: !!scene && !scene.version,
    dimensions: enabled ? keel.initial : undefined,
  };
}

/** The same candidate supplies both the preview and the purchase. A moving
 * table carries its cups before the captain commits the new layout. */
export function useOutfitting(
  ship: Ship,
  balance: number,
  rooms: readonly ItemRoom[],
  paused: boolean,
  begin: () => void,
  commit: (ship: Ship) => void,
) {
  const [piece, arrange] = useState<Item>();
  const owned = ship.items ?? [];
  const stock = { ...ship, credits: balance };
  const next = piece ? placeItem(stock, piece, rooms) : stock;
  const cancel = () => arrange(undefined);
  function order(kind: ItemKind, id: number, existing?: number) {
    const room = rooms.find((r) => r.id === id);
    if (!room || paused || ship.job) return;
    const initial = firstItem(owned, kind, room, existing);
    if (!initial) return;
    begin();
    arrange(initial);
  }
  function confirm() {
    if (next === stock || paused || ship.job) return;
    commit(next);
    cancel();
  }
  const draft = piece && {
    current: piece,
    riders: next.items?.filter((other) => other.id !== piece.id && other !== owned[other.id - 1]),
    name: itemName(piece.kind),
    issue: itemIssue(owned, piece, rooms),
    cancel,
    confirm,
    move: ([x, y]: [number, number]) => arrange((v) => v && { ...v, x, y }),
    rotate: () => arrange((v) => v && { ...v, turn: (v.turn + 1) % 4 }),
  };
  return { catalog: { owned, order, floors: rooms }, draft, cancel };
}
