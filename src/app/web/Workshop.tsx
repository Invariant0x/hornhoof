import { tr } from "./labels";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  resolvePlan,
  fits,
  resolveJoint,
  restorePlan,
  useOutfitting,
  roomCost,
  linkedCount,
  furnitureMoves,
  maySaveLayout,
  advance,
  useRoomSize,
  buildTime,
  budget,
  keptLocally,
  preview,
  reserve,
  restoreShip,
  type Ship,
  construction,
  connect,
  stage,
  siteFor,
  neighboursOf,
  useDock,
  builtRooms,
  catalogue,
  sameLayout,
  sampleHash,
  sampleRooms,
  isSampleShip,
} from "./world";
import { Yard, Decor } from "./lazyWorld";
import type { FurnitureLayout } from "@contract";
import { read, save } from "#storage";
import type { Project } from "./project";
import { Window } from "#controls";
import styles from "./preview.module.css";

const sample = (n: number) => preview(resolvePlan(n).ids);
const hull = {
  restorePlan,
  resolveJoint,
  firstFit: (plan: Parameters<typeof fits>[0], id: number) => fits(plan, id)[0],
};
function restore(server?: Project): Ship {
  const rooms = server ? undefined : sampleRooms(location.hash, linkedCount);
  if (rooms !== undefined) return sample(rooms);
  return restoreShip(server ? server.shipyard() : (read("ship") as Ship | null), hull) ?? sample(1);
}
// The local preview advances its own clock. A shared room is installed only by the server.
function useAssemblyClock(
  id: number | undefined,
  paused: boolean,
  server: boolean,
  current: { current: Ship },
  store: (ship: Ship, persist: boolean) => void,
  persistShip: (ship: Ship) => void,
  finished: () => void,
) {
  useEffect(() => {
    if (id === undefined || paused) return;
    let last = performance.now(),
      lastSaved = last;
    function tick() {
      const now = performance.now();
      const job = current.current.job;
      if (job) {
        // A project's assembly is finished by its server; the screen only shows it, short of the last step.
        const next = advance(current.current, server ? Math.min(now - last, buildTime - 1 - job.elapsed) : now - last);
        const persist = !server && (!next.job || now - lastSaved > 650);
        if (persist) lastSaved = now;
        store(next, persist);
        if (!next.job) finished();
      }
      last = now;
    }
    const saveNow = () => {
      if (!server && current.current.job) persistShip(current.current);
    };
    const timer = window.setInterval(tick, 50);
    const wake = () => (document.hidden ? saveNow() : tick());
    document.addEventListener("visibilitychange", wake);
    window.addEventListener("pagehide", saveNow);
    return () => {
      clearInterval(timer);
      saveNow();
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("pagehide", saveNow);
    };
  }, [id, paused, server]);
}

function materialSource(server: Project | undefined, participant: boolean, review: boolean, fallback: string) {
  if (participant) return tr("Строительством управляет капитан");
  if (review) return tr("Образец");
  // What last added to the stock: the result of an accepted task.
  const paid = server?.work()?.items.filter((t) => t.status === "done").sort((a, b) => (a.output?.at ?? 0) - (b.output?.at ?? 0)).at(-1);
  return paid ? tr("Материалы за результат: ") + paid.title : fallback;
}

export function useWorkshop(
  frozen: boolean,
  reduced: boolean,
  earned: number,
  rewardHint: string,
  server?: Project,
  /** Member names for furniture the crew moved on its own initiative. */
  crewNames?: Readonly<Record<string, string>>,
  scene?: { spine?: boolean; version?: string },
) {
  const participant = !!server && !server.owner;
  const paused = frozen || participant;
  const [ship, show] = useState(() => restore(server));
  const [review, inspect] = useState(
    !server && (sampleHash(location.hash) || isSampleShip(ship)),
  );
  const balance = budget(server, review, ship, earned);
  const [saved, setSaved] = useState<FurnitureLayout | undefined>(() => server?.decor());
  const [trial, tryLayout] = useState<FurnitureLayout>();
  const [decorating, rearrange] = useState(false);
  const [epoch, reload] = useState(0);
  const [open, setOpen] = useState(false);
  const [inspection, focus] = useState<{ id: number }>();
  const [progressVisible, progressBar] = useState(true);
  const [selected, select] = useState<number>();
  const current = useRef(ship);
  const plan = useMemo(() => restorePlan(ship.ids, ship.joints ?? []), [ship.ids, ship.joints]);
  const editing = decorating && !!server?.owner && !ship.job;
  const furniture = useMemo(
    () => furnitureMoves(plan.ids, editing ? (trial ?? saved) : saved),
    [plan.ids, editing, trial, saved],
  );
  const planned = useMemo(() => ({ ...plan, furniture }), [plan, furniture]);
  const { loading, dimensions: fitted } = useRoomSize(ship, scene);
  const dock = useDock(plan, fitted, balance, roomCost, confirm, cancel);
  const { draft, compatible, selection } = dock;
  const neighbours = useMemo(() => neighboursOf(plan), [plan]);
  const id = ship.job?.id ?? selected ?? compatible[0] ?? plan.ids.at(-1)!;
  const progress = ship.job ? ship.job.elapsed / buildTime : null;
  const buildingJoint = ship.job?.joint;
  const placement = useMemo(
    () => (buildingJoint ? resolveJoint(plan, buildingJoint) : draft),
    [plan, buildingJoint, draft],
  );
  const site = siteFor(placement, progress, reduced);
  const outfit = useOutfitting(ship, balance, plan.rooms, paused || !server?.owner, () => toggle(false), store);
  function persistShip(next: Ship) {
    if (server) {
      if (server.owner) void server.putShipyard(next);
    } else if (keptLocally(review, next)) save("ship", next);
  }
  async function saveLayout(next: FurnitureLayout) {
    if (!server || !maySaveLayout(!!server.owner, paused, !!current.current.job, next)) return false;
    const ok = await server.putDecor(next);
    if (ok) {
      setSaved(next);
      tryLayout(undefined);
    }
    return ok;
  }
  function store(next: Ship, persist = true) {
    current.current = next;
    show(next);
    if (persist) persistShip(next);
  }
  function cancel() {
    outfit.cancel();
    dock.clear();
  }
  function toggle(visible: boolean) {
    cancel();
    if (!visible) {
      rearrange(false);
      tryLayout(undefined);
    }
    if (current.current.job) {
      progressBar(visible);
      return;
    }
    setOpen(visible);
  }
  function change(count: number) {
    if (current.current.job) return;
    if (server) return;
    inspect(true);
    store(sample(count), false);
    toggle(false);
    select(undefined);
  }
  function start(id: number) {
    if (loading || paused || current.current.job || !dock.begin(id, !!scene?.version)) return;
    select(id);
    setOpen(false);
  }
  function confirm() {
    if (!selection?.locked || !draft || paused || current.current.job || draft.issue) return;
    const previous = { ...current.current, credits: balance };
    const valid = resolveJoint(plan, draft.joint);
    if (valid.issue) return;
    const next = reserve(previous, draft.room.id, compatible, draft.joint);
    if (next === previous) return;
    store(next);
    progressBar(true);
    cancel();
    if (location.hash) {
      try {
        history.replaceState(null, "", location.href.split("#")[0]);
      } catch {}
    }
  }
  useAssemblyClock(ship.job?.id, paused, !!server, current, store, persistShip, () => {
    select(undefined);
    setOpen(false);
  });
  const busy = !!ship.job;
  const job = ship.job ? { id, progress: progress!, stage: stage(progress!) } : undefined;
  const contents = editing ? (
    <Decor
      key={epoch}
      rooms={builtRooms(plan)}
      initial={saved}
      paused={paused}
      onClose={() => {
        tryLayout(undefined);
        rearrange(false);
      }}
      onPreview={tryLayout}
      onSave={saveLayout}
      crew={crewNames}
    />
  ) : (
    <Yard
      fitted={!!fitted}
      items={fitted ? outfit.catalog : undefined}
      onRearrange={
        !fitted && server?.owner && !busy
          ? () => {
              tryLayout(undefined);
              rearrange(true);
            }
          : undefined
      }
      neighbours={neighbours}
      rooms={catalogue}
      selected={id}
      built={plan.ids}
      available={compatible}
      onSelect={select}
      onBuild={start}
      onInspect={(id) => {
        toggle(false);
        focus({ id });
      }}
      onClose={() => toggle(false)}
      paused={loading || (busy ? frozen : paused)}
      job={job}
      credits={balance}
      rewardHint={materialSource(server, participant, review, rewardHint)}
    />
  );
  const bar = busy ? (
    progressVisible ? (
      <div className={styles.yard}>{contents}</div>
    ) : null
  ) : open ? (
    <Window title={tr("Верфь")} onClose={() => toggle(false)}>
      {contents}
    </Window>
  ) : null;
  function receive() {
    if (!server) return;
    const stored = server.decor();
    if (!sameLayout(stored, saved)) {
      setSaved(stored);
      tryLayout(undefined);
      reload((n) => n + 1);
    }
    let incoming = restore(server);
    // The server counts in steps: the progress on screen does not step back to it.
    const shown = current.current.job;
    if (incoming.job && shown?.id === incoming.job.id)
      incoming = { ...incoming, job: { ...incoming.job, elapsed: Math.max(incoming.job.elapsed, shown.elapsed) } };
    store(incoming, false);
    cancel();
    if (incoming.job) {
      // An order placed by the crew takes the yard's window: the bridge behind it must be drawn again.
      rearrange(false);
      setOpen(false);
    }
  }
  return {
    inspection,
    item: outfit.draft,
    receive,
    plan: planned,
    site,
    placement,
    selection,
    busy,
    open,
    toggle,
    change,
    construction,
    connect,
    bar,
  };
}
