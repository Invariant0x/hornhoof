import { useMemo, useRef, useState } from "react";
import { chooseConnections, fits, freePorts, portsById, previewDock, type Placement } from "./docking";
import { order, rooms, type Plan, type Point } from "./plan";
import { fitDock, firstFit, type Dimensions, type FitChange } from "./fitDock";
import { resolveFit } from "./keel";
import { minSide } from "../../../../shipyard/contract/keel.json";

export type Item = {
  id: number;
  kind: string;
  room: number;
  x: number;
  y: number;
  turn: number;
};
export type Drafts = {
  item?: {
    name: string;
    current: Item;
    riders?: readonly Item[];
    issue?: string;
    move: (point: Point) => void;
    rotate: () => void;
    confirm: () => void;
    cancel: () => void;
  };
  inspection?: { id: number };
  placement?: Placement;
  selection?: {
    locked: boolean;
    fit?: (change: FitChange) => void;
    current: Placement;
    materials?: { available: number; required: number };
    choices: readonly Placement[];
    latch: (key: string) => void;
    offset: (n: number) => void;
    rotate: () => void;
    togglePassage: (outlet: string) => void;
    confirm: () => void;
    cancel: () => void;
  };
};

/** All rooms of the catalogue, in build order. */
export const catalogue = order.map((id) => rooms.find((r) => r.id === id)!);

/** The rooms of the catalogue the plan already has. */
export const builtRooms = (plan: Plan) => catalogue.filter((r) => plan.ids.includes(r.id));

/** Where each room not yet built could dock, and which of them can be built at all. */
export function buildOptions(plan: Plan, ports = freePorts(plan), fitted?: Dimensions) {
  const available = order.filter((id) => !plan.ids.includes(id));
  const initial = fitted && available.length ? firstFit(plan, available[0]!, fitted) : undefined;
  const options = new Map(available.map((id) => {
    if (!fitted) return [id, fits(plan, id, ports)] as const;
    const fit = initial && resolveFit(plan, { ...initial.joint, id, entry: id + "." + initial.entry.direction });
    return [id, fit ? [fit] : []] as const;
  }));
  const compatible = Array.from(options)
    .filter(([, v]) => v.length)
    .map(([id]) => id);
  return { options, compatible };
}

/** Docks the room at the chosen outlet of its choices, clearing the skipped passages; undefined (nothing cleared) when there is no such outlet. */
export function latchAt(
  choices: readonly Placement[] | undefined,
  key: string,
  plan: Plan,
  ports: ReturnType<typeof freePorts>,
  skipped: Set<string>,
): Placement | undefined {
  const p = choices?.find((candidate) => candidate.out.key === key);
  if (!p) return undefined;
  skipped.clear();
  return previewDock(plan, p.out, p.entry, p.joint.gap, skipped, ports);
}

/** The passage set with this outlet skipped or restored, and the draft connected accordingly; undefined if not offered. */
export function togglePassage(draft: Placement, skipped: ReadonlySet<string>, key: string) {
  if (!draft.offers.some((o) => o.outlet === key)) return undefined;
  const next = new Set(skipped);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return { skipped: next, draft: chooseConnections(draft, next) };
}

/** The draft moved along the dock to this offset; the same draft when the gap does not change. */
export function slideDock(
  plan: Plan,
  p: Placement,
  gap: number,
  skipped: ReadonlySet<string>,
  ports: ReturnType<typeof freePorts>,
): Placement {
  const next = previewDock(plan, p.out, p.entry, gap, skipped, ports);
  return p.joint.gap === next.joint.gap ? p : next;
}

/** The draft turned to the room's next entry port. */
export function turnDock(
  plan: Plan,
  p: Placement,
  skipped: ReadonlySet<string>,
  ports: ReturnType<typeof freePorts>,
): Placement {
  const all = portsById.get(p.room.id)!;
  const next = all[(all.indexOf(p.entry) + 1) % all.length]!;
  return previewDock(plan, p.out, next, p.joint.gap, skipped, ports);
}

/** Whether the address asks for a sample ship only (`#cabin` or `#<number of rooms>`), as the art pages do. */
export const sampleHash = (hash: string) => /^#(cabin|[0-9]+)$/.test(hash);

/** How many rooms the sample ship of this address has: one for `#cabin`, the linked count for `#<number>`; else none. */
export function sampleRooms(hash: string, linked: () => number): number | undefined {
  if (hash === "#cabin") return 1;
  return /^#\d+$/.test(hash) ? linked() : undefined;
}

/** Only the opening preview has a preferred size. The captain can then resize on the deck. */
export function initialOptions(plan: Plan, ports: ReturnType<typeof freePorts>, fitted?: Dimensions) {
  const preferred = buildOptions(plan, ports, fitted);
  if (!fitted || preferred.compatible.length) return preferred;
  return buildOptions(plan, ports, { w: minSide, d: minSide });
}

/** Local placement edits stay on the deck, with the same preview and valid ports as the final order. */
export function useDock(
  plan: Plan, fitted: Dimensions | undefined, balance: number,
  price: (id: number, joint: Placement["joint"]) => number,
  confirm: () => void, cancel: () => void,
) {
  const [picked, setDraft] = useState<Placement>();
  const [locked, pin] = useState(false);
  const skipped = useRef(new Set<string>());
  const ports = useMemo(() => freePorts(plan), [plan]);
  const { options, compatible } = useMemo(() => initialOptions(plan, ports, fitted), [plan, ports, fitted]);
  const draft = picked && !!fitted === (picked.joint.w !== undefined) ? picked : undefined;
  function clear() {
    setDraft(undefined);
    skipped.current.clear();
    pin(false);
  }
  function begin(id: number, mounted: boolean) {
    const initial = options.get(id)?.[0];
    if (!initial) return false;
    setDraft(initial);
    pin(mounted);
    return true;
  }
  const selection = draft
    ? {
        current: draft,
        materials: fitted ? { available: balance, required: price(draft.room.id, draft.joint) } : undefined,
        fit: fitted
          ? (change: FitChange) => setDraft((p) => p && fitDock(plan, p, change))
          : undefined,
        choices: options.get(draft.room.id) ?? [],
        locked,
        latch: (key: string) => {
          const docked = latchAt(options.get(draft.room.id), key, plan, ports, skipped.current);
          if (docked) {
            setDraft(docked);
            pin(true);
          }
        },
        togglePassage: (key: string) => {
          const toggled = togglePassage(draft, skipped.current, key);
          if (!toggled) return;
          skipped.current = toggled.skipped;
          setDraft(toggled.draft);
        },
        offset: (n: number) => {
          const ignored = skipped.current;
          setDraft((p) => (p ? slideDock(plan, p, n, ignored, ports) : p));
        },
        rotate: () => setDraft((p) => (p ? turnDock(plan, p, skipped.current, ports) : p)),
        cancel,
        confirm,
      }
    : undefined;
  return { draft, compatible, selection, begin, clear };
}
