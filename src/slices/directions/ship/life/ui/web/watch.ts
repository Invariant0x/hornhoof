import type { Language } from "#locale";
import type { LifeItem, LifeSurface } from "@contract";
import type {
  LifePersonWithProfile as LifePerson,
  LifeSnapshotWithProfiles as LifeSnapshot,
} from "../../../routines/contract/life";
import type { Cast } from "./appearance";
import { personName, roomName, actionName } from "./labels";
import { Roster } from "./roster";
import { Traffic, bodyAt } from "./traffic";
import { matIds, type SeatLocation } from "./seats";
import { Routes, length, type Layout } from "./routes";
import { overlapsRoll, starterBeds, starterMats, starterPosts, starterSurface } from "./starter01";
import {
  before,
  type PriorPose,
  duration,
  orientation,
  seated,
  step,
  type Motion,
  type Leg,
} from "./motion";
import { bunks, sleeping } from "./posture";
export { sleeping } from "./posture";
export type { Motion } from "./motion";
import { roles, routine, SLEEP_SECONDS, type Role, type Period, type Activity } from "./rhythm";
export { SHIP_START_SECONDS, SHIP_TIME_SCALE, shipClock, roles, type Role } from "./rhythm";

export type Duty = "work" | "idle" | "offline";
const names: Record<Role, string> = {
  mira: "Мира",
  tech: "Лев",
  diner: "Лина",
  cook: "Ян",
  botanist: "Эли",
  engineer: "Дамир",
};
const posts = {
  mira: "helm",
  tech: "tech",
  diner: "pantry",
  cook: "kettle",
  botanist: "garden",
  engineer: "engineer",
};
const home: Record<Role, number> = { mira: 1, tech: 1, diner: 10, cook: 10, botanist: 13, engineer: 17 };
const busy: Record<Role, string> = {
  mira: "Следит за курсом",
  tech: "Чинит палубный люк",
  diner: "Сверяет сводки",
  cook: "Готовит обед",
  botanist: "Проверяет растения",
  engineer: "Настраивает реактор",
};

export type Instruction =
  | { type: "move"; x: number; z: number }
  | { type: "sit"; seat: string }
  | { type: "post"; roomId: number }
  | { type: "rest" }
  | { type: "resume" }
  | { type: "airlock" };
export interface CrewReport {
  id: string;
  name: string;
  room: string;
  action: string;
  working: boolean;
  readyToExit?: boolean;
  level?: number;
}
type Person = {
  id: string;
  slot: number;
  role: Role;
  site: string;
  post: string;
  target: string;
  due: number;
  period: Period;
  active: boolean;
  meeting?: string;
  tour?: { target: string; rooms: number[]; pauseUntil?: number; deadline: number };
  taskSeat?: string;
  hasTask?: boolean;
  fresh: boolean;
  missed: number;
  wakeBy: number;
  leg?: Leg;
  order?: { type: Instruction["type"]; target: string; expires: number };
  state: Motion;
  pace: number;
  /** Walking pace without the rush of an evacuation. */
  cruise: number;
  prior?: PriorPose;
  retryAt?: number;
  yieldFor?: string;
  redirecting?: boolean;
  /** Key of the server activity this person last answered. */
  lifeKey?: string;
  /** Standing spot made for a surface, with the key that it was made for. */
  spot?: { key: string; site: string };
  /** Item visually held. It follows the server only on arrival. */
  hand?: string;
  /** Mat this person sleeps on, kept while the server says so. */
  mat?: string;
};
type Desire = { key: string; sleep?: boolean; site?: string; rush?: boolean; person: LifePerson };
export type ItemPlace =
  | { item: LifeItem; hand: string }
  | { item: LifeItem; at: { x: number; y: number; z: number; yaw: number } };
const berths = Object.keys(bunks);
// Server surfaces of the sleeping places and the figure's own berths for them.
const bunkSites: Record<string, string> = {
  "10-bunk-0": "leftLower",
  "10-bunk-1": "leftBed",
  "10-bunk-2": "rightLower",
  "10-bunk-3": "rightBed",
  "10-bunk-4": "leftSouth",
  "10-bunk-5": "rightSouth",
};
const matSites = ["spare", "spareMid", "spareTop", "spareBow"];
const eating = (kind: Activity) => kind === "breakfast" || kind === "lunch" || kind === "dinner";
const mealTitle = (kind: Activity) =>
  kind === "breakfast"
    ? "Завтракает"
    : kind === "lunch"
      ? "Обедает"
      : kind === "dinner"
        ? "Ужинает"
        : "Пьёт чай";
const note = (stop: string, kind: Activity) =>
  seated(stop)
    ? mealTitle(kind)
    : stop.startsWith("spare")
      ? "Спит на мате"
      : sleeping(stop)
        ? "Спит на койке"
        : stop === "room3"
          ? "Смотрит на карту"
          : stop === "lookout" || stop === "room26"
            ? "Смотрит в иллюминатор"
            : stop === "books"
              ? "Читает"
              : "Отдыхает";

const preferred: Record<Role, string[]> = {
  tech: ["rightLower", "spare"],
  cook: ["leftLower", "spareMid"],
  mira: ["cabinEast", "rightSouth", "rightBed", "spare"],
  diner: ["cabinWest", "leftSouth", "leftBed", "spareTop"],
  botanist: ["leftSouth", "leftBed", "spareMid"],
  engineer: ["rightSouth", "rightBed", "spareBow"],
};
const freeTime: Record<Role, string[]> = {
  mira: ["lookout", "books", "room3", "room12"],
  tech: ["idle", "room5", "room24", "room19"],
  diner: ["books", "room26", "room3", "room5", "study"],
  cook: ["reading", "vest", "room21", "room12"],
  botanist: ["room14", "water", "room26", "room12", "testBench"],
  engineer: ["room12", "driveAisle", "room3", "room18", "backup"],
};
const EPSILON = 1e-7;
/** A longer gap between two frames is one nobody watched (a hidden tab gives none): it is not replayed. */
const UNWATCHED_SECONDS = 60;
export class Watch {
  private readonly routes: Routes;
  private readonly traffic: Traffic;
  private readonly team: Person[] = [];
  private readonly roster: Roster;
  private readonly stations: string[];
  private readonly defaults: Set<string>;
  private requested?: ReadonlySet<string>;
  private time?: number;
  private invited: string[] = [];
  private snapshot?: LifeSnapshot;
  private slots = new Map<string, { x: number; y: number; z: number; yaw: number } | null>();
  private surfaces = new Map<string, LifeSurface>();
  private shelved = new Map<string, { surface: string; slot: number }>();
  private lives = new Map<string, LifePerson>();
  private things = new Map<string, LifeItem>();
  private readonly holders = new Map<string, string>();
  private readonly drawn: ItemPlace[] = [];
  constructor(
    private ids: ReadonlySet<number>,
    layout: Layout,
    previous?: Watch,
  ) {
    this.routes = new Routes(ids, layout);
    this.traffic = new Traffic(this.routes);
    // Only the station depends on the deck. The optional directory supplied by
    // the host determines who is aboard, including before their room is built.
    const fallback: Partial<Record<Role, string>> = {
      mira: "front",
      diner: this.routes.has("study") ? "study" : "bridge",
      botanist: "testBench",
      engineer: this.routes.has("backup") ? "backup" : ids.has(13) ? "testBench" : "vest",
    };
    this.defaults = new Set(roles.filter((role) => ids.has(home[role])));
    const standard = roles.map((role) => {
      const native = role === "cook" && ids.has(11) ? "range" : posts[role];
      return this.routes.has(native) ? native : fallback[role]!;
    });
    // A compact flight deck fits the six regular stations, two stools and
    // two open tablet stations. Larger assemblies expose additional seats.
    const rooms = layout.rooms.filter((r) => ids.has(r.id)).length;
    const capacity = Math.min(18, 10 + Math.max(0, rooms - 1) * 2);
    const spare = [...this.routes.seats.values()]
      .filter((seat) => seat.kind !== "bench" && seat.kind !== "pilot")
      .map((seat) => seat.id);
    const extra = ["lookout", "idle", "vest", "bridge", "reading", "books", "water", "driveAisle"];
    this.stations = this.routes.starter01
      ? [...starterPosts]
      : [...new Set([...standard, ...spare, ...extra.filter((id) => this.routes.has(id))])].slice(0, capacity);
    this.roster = new Roster(this.stations.length, previous?.roster);
    this.syncRoster(previous?.requested, previous?.team);
  }
  syncRoster(rosterIds?: ReadonlySet<string>, priorTeam?: Person[]) {
    this.requested = rosterIds;
    if (this.placeRoster(priorTeam) && this.invited.length) this.organizeMeeting();
  }
  private placeRoster(priorTeam?: Person[]) {
    const next = this.roster.update(this.requested ?? this.defaults, this.invited);
    if (!next) return false;
    const old = new Map(this.team.map((p) => [p.id, p]));
    this.team.length = 0;
    for (const { slot, id, role } of next) {
      const post = this.stations[slot]!;
      const kept = old.get(id);
      if (kept) {
        old.delete(id);
        if (kept.slot !== slot) {
          kept.slot = kept.state.slot = slot;
          kept.post = post;
          // A new colleague can take over a station without teleporting
          // its former occupant to a different seat.
          kept.due = 0;
        }
        this.team.push(kept);
        continue;
      }
      const state: Motion = {
        id,
        slot,
        role,
        site: "",
        x: 0,
        z: 0,
        floor: 0.052,
        yaw: 0,
        walk: 0,
        stride: 0,
        settled: 1,
        room: home[role],
        working: false,
        task: "",
      };
      const prior = priorTeam?.find((member) => member.id === id);
      const person: Person = {
        id,
        slot,
        role,
        site: post,
        post,
        target: post,
        pace: 1.11 + (slot % 6) * 0.031,
        cruise: 1.11 + (slot % 6) * 0.031,
        due: 0,
        active: false,
        fresh: true,
        period: routine(role, 0),
        missed: prior?.missed ?? 0,
        wakeBy: prior?.wakeBy ?? Infinity,
        state,
      };
      this.team.push(person);
      this.arrive(person, post);
    }
    for (const p of old.values()) this.clear(p);
    return true;
  }
  // The server's household snapshot. No requests are made here: the caller
  // passes whatever it last received, or nothing to restore the old timetable.
  life(snapshot?: LifeSnapshot) {
    if (snapshot === this.snapshot) return;
    const was = this.snapshot;
    this.snapshot = snapshot;
    this.slots.clear();
    this.surfaces = new Map(
      snapshot?.surfaces.map((s) => [s.id, this.routes.starter01 ? starterSurface(s) : s]),
    );
    this.lives = new Map(snapshot?.people.map((q) => [q.id, q]));
    this.things = new Map(snapshot?.items.map((i) => [i.id, i]));
    if (!snapshot) this.shelved.clear();
    // Opened in the middle of an evacuation: nobody walks here from an old
    // place. The next advance puts everyone where the server's steps lead.
    if (snapshot?.alarm && !was) for (const p of this.team) p.fresh = true;
    for (const item of snapshot?.items ?? [])
      if ("surface" in item.at) this.shelved.set(item.id, item.at);
    const now = this.time;
    for (const p of this.team) {
      const key = this.desire(p, false)?.key;
      if (key === p.lifeKey) continue;
      p.lifeKey = key;
      if (now !== undefined && !p.fresh) this.refresh(p, now);
    }
  }
  private slot(surface: LifeSurface, index: number) {
    const key = surface.id + "#" + index;
    let place = this.slots.get(key);
    if (place === undefined) {
      const at = surface.slots[Math.min(index, surface.slots.length - 1)];
      const spot = at && this.routes.locate(surface.room, surface.furniture, at[0], at[1]);
      place = spot ? { x: spot.x, y: at![2], z: spot.z, yaw: spot.angle } : null;
      this.slots.set(key, place);
    }
    return place;
  }
  private desire(p: Person, build = true): Desire | undefined {
    const person = this.lives.get(p.id);
    if (!person || p.active || p.order || p.meeting || p.tour) return;
    const { activity, step } = person;
    if (activity === "sleep") {
      const key = ["sleep", step?.seat, step?.surface].join("|");
      return { key, sleep: true, site: build ? this.berth(p, person) : undefined, person };
    }
    if (activity === "hold") return { key: "hold", site: p.target, person };
    const alarm = this.snapshot?.alarm;
    const rush = activity === "evacuate";
    // An item still in this person's hands that the server has already given
    // to someone else is carried over to them before anything else.
    const owed = this.owed(p);
    const surface = step?.surface ? this.surfaces.get(step.surface) : undefined;
    const key = [activity, step?.seat, step?.surface, step?.kind === "give" ? step.with : undefined, owed, alarm?.id].join("|");
    if (!build) return { key, person, rush };
    let site: string | undefined;
    const seat = step?.seat && this.seatId(step.seat);
    if (owed) site = this.beside(p, owed);
    else if (seat && this.chair(seat) && !this.reserved(seat, p)) site = seat;
    else if (surface) site = this.stand(p, surface);
    else if (step?.with) site = this.beside(p, step.with);
    if (alarm) {
      const closed = (id?: string) => !!id && this.routes.has(id) && alarm.rooms.includes(this.routes.get(id).room);
      if (closed(site)) site = undefined;
      // A figure already out of the evacuated rooms never goes back in; one
      // inside leaves for the safe room as soon as the server's step does not
      // already lead out.
      if (!site) {
        const inside = alarm.rooms.includes(p.state.room);
        site = rush || inside ? this.refuge(p, alarm) : this.routes.has(p.site) ? p.site : undefined;
      }
    }
    return { key, site, rush, person };
  }
  // Someone stands beside this person with the item the server is handing over.
  private receiving(p: Person) {
    for (const q of this.team) {
      if (q === p || q.leg) continue;
      const step = this.lives.get(q.id)?.step;
      if (step?.kind === "give" && step.with === p.id && length(q.state, p.state) < 2) return true;
    }
    return false;
  }
  private deployed(p: Person) {
    return matIds.reduce((bits, id, index) =>
      this.reserved(id, p) ? bits | (1 << index) : bits, 0);
  }
  private starterBed(p: Person) {
    const available = (site: string) => {
      if (!this.free(p, site)) return false;
      const mat = starterMats[site as keyof typeof starterMats];
      if (!mat) return true;
      return !this.team.some((q) => {
        if (q === p || q.fresh) return false;
        const body = bodyAt(this.routes, q.state);
        const point = this.frame(1).local(body.x, body.z);
        if (overlapsRoll(mat, point)) return true;
        if (!q.leg || sleeping(q.leg.to)) return false;
        const end = q.leg.path.at(-1)!;
        return overlapsRoll(mat, this.frame(1).local(end.x, end.z));
      });
    };
    // A sleeper keeps the same place when a neighbour wakes up.
    if (!starterBeds.includes(p.target) || !available(p.target)) return starterBeds.find(available);
    return p.target;
  }

  // The berth the server named, or one of the mats for its shared mat
  // surface in a steady order: nobody lies on someone else's place.
  private berth(p: Person, person: LifePerson) {
    const { step } = person;
    const named = step?.seat && sleeping(step.seat) ? step.seat : step?.surface ? bunkSites[step.surface] : undefined;
    if (named && this.routes.has(named) && this.free(p, named)) return named;
    if (step?.surface?.startsWith("01-mat")) {
      if (this.routes.starter01) return this.starterBed(p);
      if (!(p.mat && this.routes.has(p.mat) && this.free(p, p.mat)))
        p.mat = matSites.find((id) => this.routes.has(id) && this.free(p, id));
      return p.mat;
    }
  }
  // The person whose cup this one still holds although the server gave it away.
  private owed(p: Person) {
    const held = p.hand ? this.things.get(p.hand) : undefined;
    const to = held && "person" in held.at ? held.at.person : undefined;
    return to && to !== p.id && this.team.some((q) => q.id === to) ? to : undefined;
  }
  private spotted(p: Person, key: string, make: () => string | undefined) {
    if (p.spot?.key === key && this.routes.has(p.spot.site)) return p.spot.site;
    const old = p.spot?.site;
    if (old && old !== p.site && old !== p.leg?.to && old !== p.target) this.routes.discard(old);
    const site = make();
    if (site) p.spot = { key, site };
    return site;
  }
  // A place next to another person, on this one's side, facing them.
  private beside(p: Person, id: string) {
    const q = this.team.find((t) => t.id === id);
    if (!q || q === p) return;
    const node = q.leg?.to ?? q.site;
    if (!this.routes.has(node)) return;
    const at = this.routes.get(node);
    const key = ["with", id, node, at.x.toFixed(2), at.z.toFixed(2)].join("|");
    return this.spotted(p, key, () => {
      const dx = p.state.x - at.x,
        dz = p.state.z - at.z;
      const d = Math.hypot(dx, dz) || 1;
      const busy = this.occupied(p);
      for (const gap of [0.85, 1.1, 0.65]) {
        const site = this.routes.closest(
          at.x + (dx / d) * gap,
          at.z + (dz / d) * gap,
          (point) => busy.every((b) => length(b, point) > 0.55),
        );
        if (!site) continue;
        const spot = this.routes.get(site);
        spot.facing = Math.atan2(spot.z - at.z, at.x - spot.x);
        return site;
      }
    });
  }
  // Where the evacuated go: the server's safe room, else the first room of
  // the ship that is not being cleared.
  private refuge(p: Person, alarm: NonNullable<LifeSnapshot["alarm"]>) {
    const rooms =
      alarm.safe !== undefined
        ? [alarm.safe]
        : [1, 10, 3, 12, 27, 13, 17].filter((room) => this.ids.has(room) && !alarm.rooms.includes(room));
    for (const room of rooms) {
      const site = this.spotted(p, ["safe", room, p.slot].join("|"), () =>
        this.routes.post(room, p.slot, this.occupied(p)),
      );
      if (site) return site;
    }
  }
  // Stand where the surface's approach lies now, after any rearrangement.
  private stand(p: Person, surface: LifeSurface) {
    const where = this.routes.locate(surface.room, surface.furniture, surface.approach[0], surface.approach[1]);
    if (!where) return;
    const key = [surface.id, surface.furniture, where.room, where.x.toFixed(2), where.z.toFixed(2)].join("|");
    return this.spotted(p, key, () => {
      const busy = this.routes.starter01 ? this.occupied(p) : undefined;
      const site = this.routes.closest(
        where.x, where.z, busy && ((q) => busy.every((other) => length(q, other) > 0.54)),
      );
      if (!site) return;
      const node = this.routes.get(site);
      const slot = this.slot(surface, 0);
      if (slot) node.facing = Math.atan2(node.z - slot.z, slot.x - node.x);
      return site;
    });
  }
  /** Where every item is drawn right now, in deck coordinates. */
  itemPlaces(): ItemPlace[] {
    const holders = this.holders;
    holders.clear();
    for (const p of this.team) if (p.hand) holders.set(p.hand, p.id);
    const places = this.drawn;
    places.length = 0;
    for (const item of this.snapshot?.items ?? []) {
      const holder = "person" in item.at ? item.at.person : undefined;
      const carried = holder && holders.get(item.id) === holder ? holder : holders.get(item.id);
      if (carried) {
        places.push({ item, hand: carried });
        continue;
      }
      const at = "surface" in item.at ? item.at : this.shelved.get(item.id);
      const surface = at && this.surfaces.get(at.surface);
      // Closed storage hides what is inside: nothing is drawn there.
      if (surface?.kind === "locker") continue;
      // Whoever lies on the bunk has the figure's own quilt over them: the
      // folded plaid is put away on the berth while they sleep or are on
      // their way to it.
      if (item.kind === "blanket" && at && this.sleepsOn(at.surface)) continue;
      const slot = surface && this.slot(surface, at.slot);
      if (slot) places.push({ item, at: slot });
      else if (holder && this.lives.has(holder)) places.push({ item, hand: holder });
    }
    return places;
  }
  private sleepsOn(surface: string) {
    const berth = bunkSites[surface];
    if (!berth) return false;
    for (const p of this.team) if (p.site === berth || p.target === berth || p.leg?.to === berth) return true;
    return false;
  }
  private itemSpot(id: string) {
    const at = this.shelved.get(id);
    const surface = at && this.surfaces.get(at.surface);
    return surface && this.slot(surface, at!.slot);
  }
  // Items change hands only where the person is: on arrival or beside the
  // item. A figure that is still walking keeps carrying, or leaves, the item
  // on its surface, so nothing jumps across the room.
  private hands(p: Person, person?: LifePerson) {
    if (!person || !this.snapshot) {
      p.hand = undefined;
      return;
    }
    // A cup in use belongs in the hand only when it lies on the surface the
    // person is using (or is already theirs). Never fetch it from across the deck.
    const item = person.step?.kind === "use" ? person.step.item : undefined;
    const shelf = item ? this.shelved.get(item) : undefined;
    const used = item && (!shelf || shelf.surface === person.step?.surface) ? item : undefined;
    const want = person.holding ?? used;
    // Handing over: the cup leaves the giver's hand for this one's in a single
    // step, while the two stand together. It never lands on a surface between.
    const giver = want ? this.team.find((q) => q !== p && q.hand === want) : undefined;
    if (giver && length(giver.state, p.state) < 2) {
      giver.hand = undefined;
      giver.due = Math.min(giver.due, this.time ?? 0);
    }
    if (p.hand === want) return;
    const arrived = !p.leg && p.site === p.target;
    const near = (id?: string) => {
      const spot = id ? this.itemSpot(id) : undefined;
      return !!spot && length(spot, p.state) < 1.1;
    };
    if (p.hand && !(arrived || near(p.hand))) return;
    if (want && this.things.has(want)) {
      const elsewhere = this.team.some((q) => q !== p && q.hand === want);
      const known = this.shelved.has(want);
      if (!elsewhere && (!known || arrived || near(want))) p.hand = want;
      else p.hand = undefined;
    } else p.hand = undefined;
  }
  waiting(): readonly string[] {
    return this.roster.waiting;
  }
  private clear(p: Person) {
    for (const site of [p.site, p.target, p.order?.target, p.leg?.to, p.meeting, p.tour?.target])
      if (site) this.routes.discard(site);
  }
  private arrive(p: Person, site: string, yaw?: number) {
    if (p.site !== site && p.order?.target !== p.site && p.target !== p.site)
      this.routes.discard(p.site);
    p.site = site;
    p.redirecting = false;
    p.prior = undefined;
    p.leg = undefined;
    const node = this.routes.get(site);
    const s = p.state;
    s.site = site;
    s.x = node.x;
    s.z = node.z;
    s.floor = node.floor;
    s.room = node.room;
    s.walk = 0;
    s.stride = 0;
    s.settled = 1;
    s.destination = undefined;
    s.yaw = yaw ?? orientation(this.routes, node);
    s.feet = undefined;
    s.gaze = 0;
  }
  frame(room: number) {
    return this.routes.frame(room);
  }
  private seatId(id: string) {
    // The existing life protocol can send either legacy seat at the table.
    // Both now compete for the same single stool and the same reservation.
    return this.routes.starter01 && id === "break" ? "tea" : id;
  }
  chair(id: string) {
    return this.routes.seats.get(id);
  }
  private reserved(id: string, skip?: Person) {
    return this.team.find(
      (p) =>
        p !== skip &&
        (p.target === id ||
          p.leg?.to === id ||
          (p.site === id && (!p.leg || p.leg.elapsed < p.leg.leave))),
    );
  }
  seats(): readonly SeatLocation[] {
    return Array.from(this.routes.seats.values(), ({ id, x, y, z, room }) => {
      const point = this.frame(room).deck(x, z);
      const owner = this.reserved(id);
      return owner ? { id, ...point, y, occupiedBy: owner.id } : { id, ...point, y };
    });
  }
  private free(p: Person, site: string) {
    return (
      this.routes.has(site) &&
      !this.team.some(
        (q) =>
          p !== q &&
          ((q.active && q.post === site) ||
            q.target === site ||
            q.leg?.to === site ||
            (q.site === site && !q.leg)),
      )
    );
  }
  private leisure(p: Person) {
    if (p.slot >= roles.length && this.free(p, p.post) && p.period.activity !== "walk") return p.post;
    const list = freeTime[p.role].filter((site) => this.free(p, site));
    if (p.period.activity === "walk") {
      const goals = list.filter((site) => site !== p.site);
      if (goals.length === 0)
        for (const name of ["bay", "bridge", "port2", "corner"]) {
          if (name !== p.site && this.free(p, name)) goals.push(name);
        }
      if (goals.length) return goals[p.period.index % goals.length]!;
    }
    return (
      list[0] ??
      [
        "books",
        "idle",
        "lookout",
        "vest",
        "pause",
        "bay",
        "west",
        "bridge",
        "corner",
        "port2",
        "front",
        "east",
      ].find((site) => this.free(p, site)) ??
      p.site
    );
  }
  private taskSeat(p: Person, assigned?: string) {
    // Assigned work uses real chairs. Jobs without a free chair keep the
    // associated physical post rather than sharing someone else's seat.
    const room = this.routes.get(assigned ?? p.post).room;
    const retained = assigned && this.chair(assigned) ? assigned : (p.taskSeat ?? p.post);
    const seat = this.chair(retained);
    if (seat && (!assigned || seat.room === room) && this.free(p, retained)) return retained;
    // The physical greenhouse, range and engine tasks have equipment
    // in their own room and cannot migrate to a distant dining table.
    if (
      p.id === p.role &&
      (!assigned || assigned === p.post) &&
      (p.post === "garden" || p.post === "range" || p.post === "engineer")
    )
      return;
    const options = [...this.routes.seats.values()].filter(
      (c) =>
        (c.kind === "desk" || c.kind === "table" || c.kind === "bench") &&
        this.free(p, c.id) &&
        (c.room === room || !assigned) &&
        this.routes.path(p.site, c.id).length > 0,
    );
    const rank = (seat: (typeof options)[number]) =>
      (seat.keyboard ? 0 : seat.kind === "desk" ? 2 : seat.kind === "table" ? 4 : 6) +
      (seat.room === room ? 0 : 1);
    return options.sort((a, b) => rank(a) - rank(b))[0]?.id;
  }

  private assignment(p: Person, now: number) {
    const kind = p.period.activity;
    const order = p.order;
    // The invitation borrows this person's place until the meeting ends.
    // A subsequent explicit command releases it immediately.
    if (p.meeting) return p.meeting;
    if (order && order.type !== "post") return order.target;
    if (p.tour) return p.tour.target;
    if (!p.active && !order && this.team.length === 1) {
      const life = this.lives.get(p.id);
      const pilot = this.routes.starter01 ? !life?.step && life?.activity !== "sleep" : p.id === "captain";
      if (pilot) return this.routes.has("helm") ? "helm" : p.post;
    }
    if (p.active) {
      p.taskSeat = p.hasTask ? this.taskSeat(p, order?.target) : undefined;
      const post = p.taskSeat ?? order?.target ?? p.post;
      if (this.reserved(post, p)) {
        // A seat may already be occupied when a hire arrives. Use a free
        // spot in this room until the assigned station becomes available.
        p.due = Math.min(p.due, now + 1);
        if (p.target.startsWith("spot") && this.routes.has(p.target)) return p.target;
        const room = this.routes.get(post).room;
        return this.routes.post(room, p.slot, this.occupied(p)) ?? this.leisure(p);
      }
      return post;
    }
    const life = this.desire(p);
    p.lifeKey = life?.key;
    p.pace = p.cruise * (life?.rush ? 1.7 : 1);
    if (life && !life.sleep) {
      // A seat held by someone else frees up later. Look again soon.
      if (!life.site) p.due = Math.min(p.due, now + 4);
      return life.site ?? this.leisure(p);
    }
    if (life?.sleep || (!life && ((kind === "sleep" && now + EPSILON < p.wakeBy) || p.missed > EPSILON))) {
      if (life?.site) return life.site;
      if (sleeping(p.target) && this.free(p, p.target)) return p.target;
      const available = this.routes.starter01 ? this.starterBed(p) : [...preferred[p.role], ...berths].find(
        (id) =>
          (!id.startsWith("spare") || !this.ids.has(10) || this.team.length > 6) &&
          (!this.ids.has(12) || !id.endsWith("Bed")) &&
          this.free(p, id),
      );
      if (available) return available;
      // No free berth. Wait in a quiet area and try again in one ship minute.
      p.due = Math.min(p.due, now + 10);
      return this.leisure(p);
    }
    if (!life && (eating(kind) || kind === "tea")) {
      const places = this.ids.has(12)
        ? ["mess0", "mess1", "mess2", "mess3"]
        : p.role === "diner" || p.role === "cook"
          ? ["cup", "break", "tea", "cupWest", "cupEast", "cupSouth"]
          : ["tea", "break", "cup", "cupWest", "cupEast", "cupSouth"];
      const seat = places.find((id) => this.free(p, id));
      if (seat) return seat;
      p.due = Math.min(p.due, now + 6);
    }
    return this.leisure(p);
  }
  private refresh(p: Person, now: number, first = false) {
    const old = p.period.activity;
    if (!p.active) p.taskSeat = undefined;
    const offset = p.slot < 6 ? 0 : (p.slot * 733) % 9500;
    const period = routine(p.role, now + offset);
    p.period = { ...period, end: period.end - offset };
    if (!first && old !== "sleep" && p.period.activity === "sleep") p.missed = 0;
    // If catch-up sleep extends into tonight, do not schedule a second
    // full night back-to-back. Once awake, resume the usual next cycle.
    if (p.wakeBy <= now + EPSILON) {
      p.missed = 0;
      if (p.period.activity !== "sleep") p.wakeBy = Infinity;
    }
    if (p.order && p.order.expires <= now + EPSILON) p.order = undefined;
    p.due = Math.min(p.period.end, p.order?.expires ?? Infinity);
    let target = this.assignment(p, now);
    const deployed = this.routes.starter01 ? this.deployed(p) : 0;
    if (!this.routes.clearOfMats(target, deployed)) {
      const node = this.routes.get(target);
      const busy = this.occupied(p);
      target = this.spotted(p, "beside-mat:" + target + ":" + deployed, () =>
        this.routes.closest(node.x, node.z, (pt) => busy.every((b) => length(b, pt) > 0.54), deployed),
      ) ?? p.site;
      p.due = Math.min(p.due, now + 4);
    }
    if (p.target !== target) {
      if (!first && !p.leg && p.site !== target) p.prior ??= before(p.state);
      p.retryAt = 0;
      p.yieldFor = undefined;
    }
    p.target = target;
    // A waking time holds for who is in bed or heading there. Kept there past it (the server says so),
    // the next one is counted anew: a moment left in the past would be stepped towards for ever.
    if (sleeping(target) ? p.wakeBy <= now + EPSILON : p.wakeBy > now + EPSILON) p.wakeBy = Infinity;
    if (first) {
      if (!p.order && !p.meeting && !p.tour) {
        let origin = target;
        if (!this.routes.starter01 && !p.active && now < 1 && p.id === "diner" && this.free(p, "aft")) origin = "aft";
        else if (!p.active && now < 1 && p.period.activity === "walk" &&
          (!this.routes.starter01 || !sleeping(target)) && this.free(p, p.post))
          origin = p.post;
        const spot = this.routes.get(origin);
        // The default posts of people not yet placed are not occupied.
        const present = this.routes.starter01 ? this.team.filter((q) => !q.fresh) : this.team;
        if (!this.traffic.canAppear(p, spot, present)) {
          origin = this.routes.post(spot.room, p.slot, this.occupied(p)) ?? origin;
        }
        this.arrive(p, origin);
      }
    }
    if (p.leg && p.leg.to !== target) this.redirect(p);
  }

  // A moving person can turn back only where stopping will not cut off a
  // reserved crossing. Finish sitting down or standing up before redirecting.
  private redirect(p: Person) {
    const trip = p.leg!;
    if (trip.elapsed < 0) {
      // A later traveller may have booked this very patch of floor after
      // our queued start. Do not cancel the step that clears it for them.
      if (!this.traffic.canStop(p, this.team)) {
        p.redirecting = true;
        return;
      }
      if (trip.to !== p.order?.target) this.routes.discard(trip.to);
      p.leg = undefined;
      return;
    }
    p.redirecting = true;
    if (trip.elapsed < trip.leave || trip.elapsed >= trip.leave + trip.span) return;
    if (!this.traffic.canStop(p, this.team)) return;
    const marker = this.routes.stopAt(p.state);
    if (!marker) return;
    if (trip.to !== p.order?.target) this.routes.discard(trip.to);
    this.arrive(p, marker, p.state.yaw);
  }
  exitPoint() {
    const spot = this.routes.get(this.routes.has("room22") ? "room22" : "port2");
    return { x: spot.x, z: spot.z };
  }
  private occupied(p: Person) {
    return this.team
      .filter((q) => q !== p)
      .flatMap((q) => {
        const points = [bodyAt(this.routes, q.state) as { x: number; z: number }];
        for (const name of new Set([q.target, q.post, q.order?.target])) {
          if (!name || !this.routes.has(name)) continue;
          const seat = this.chair(name);
          points.push(seat ? this.frame(seat.room).deck(seat.x, seat.z) : this.routes.get(name));
        }
        return points;
      });
  }
  private sharedPost(p: Person, room: number) {
    if (this.routes.get(p.post).room === room) return p.post;
    const seats = [...this.routes.seats.values()].filter(
      (s) => s.room === room && !this.reserved(s.id, p),
    );
    if (room === 3) return seats.find((c) => c.id === "council" + p.slot)?.id ?? seats[0]?.id;
    const seat =
      seats.find((c) => c.keyboard) ??
      seats.find((c) => c.kind === "desk") ??
      seats.find((c) => c.kind === "table");
    if (seat) return seat.id;
    return this.routes.post(room, p.slot, this.occupied(p));
  }
  private releaseActivity(p: Person) {
    const site = p.meeting ?? p.tour?.target;
    if (site && site !== p.site && site !== p.leg?.to) this.routes.discard(site);
    p.meeting = undefined;
    p.tour = undefined;
  }

  // This is only a spatial invitation. It never creates work or chooses
  // participants. A follow-up invitation preserves earlier reservations.
  gather(ids: readonly string[]) {
    this.invited = [...new Set(ids)];
    this.placeRoster();
    return this.organizeMeeting();
  }
  private organizeMeeting() {
    const now = this.time ?? 0;
    const included = new Set(this.invited);
    for (const p of this.team) {
      if (!p.meeting || included.has(p.id)) continue;
      this.releaseActivity(p);
      this.refresh(p, now);
    }
    const group = this.team.filter((p) => included.has(p.id) && p.order?.type !== "airlock");
    // Reachability and venue priority decide where the conversation takes
    // place. Chair count only decides who stands. A detached room cannot win.
    const venues = [[3, "room3"], [12, "room12"], [11, "room11"], [1, "bridge"]] as const;
    const venue = venues.find(([room, site]) =>
      !this.snapshot?.alarm?.rooms.includes(room) && this.routes.path("bridge", site).length,
    );
    if (venue && group.length) {
      const [room, site] = venue;
      const seats = [...this.routes.seats.values()]
        .filter((c) => c.room === room && (c.kind === "council" || c.kind === "table" ||
          c.kind === "bench" || (room === 11 && c.kind === "desk")))
        .sort((a, b) => Number(a.kind === "bench") - Number(b.kind === "bench"));
      const frame = this.frame(room);
      const occupied = seats.map((chair) => frame.deck(chair.x, chair.z));
      const table = seats.find((c) => c.service)?.service?.center;
      const tableCenter = table ? frame.deck(table.x, table.z) : this.routes.get(site);
      for (const p of group) {
        if (p.meeting) continue;
        const table =
          seats.find((c) => this.reserved(c.id) === p && this.routes.path(p.site, c.id).length) ??
          seats.find((c) => !this.reserved(c.id, p) && this.routes.path(p.site, c.id).length);
        let target = table?.id;
        if (!target) {
          const point = this.routes.meetingSpot(room, tableCenter, p.slot, [
            ...occupied, ...this.occupied(p),
          ], this.deployed(p));
          if (point && this.routes.path(p.site, point).length) target = point;
          else if (point) this.routes.discard(point);
        }
        if (target) {
          this.releaseActivity(p);
          p.meeting = target;
          this.refresh(p, now);
          // A newly visible invitee has no previous on-screen position.
          // Start at their reserved place, never at somebody else's post.
          if (p.fresh) this.arrive(p, p.target);
        }
      }
    }
    const accepted = new Set(group.filter((p) => p.meeting).map((p) => p.id));
    return {
      joined: this.invited.filter((id) => accepted.has(id)),
      waiting: this.invited.filter((id) => !accepted.has(id)),
    };
  }
  private nextVisit(p: Person, rooms: number[], now: number) {
    while (rooms.length) {
      const room = rooms.shift()!;
      const site = this.routes.post(room, p.slot + rooms.length, this.occupied(p));
      if (!site) continue;
      if (!this.routes.path(p.site, site).length || length(this.routes.get(site), p.state) < 0.68) {
        this.routes.discard(site);
        continue;
      }
      p.tour = { target: site, rooms, deadline: now + 110 };
      return true;
    }
    return false;
  }
  patrol(id: string) {
    const p = this.team.find((q) => q.id === id);
    if (!p || p.tour || p.meeting || (p.order && p.order.type !== "post")) return false;
    const rooms = [...this.ids].filter((room) => room !== p.state.room);
    if (!rooms.length) rooms.push(p.state.room, p.state.room);
    const now = this.time ?? 0;
    if (!this.nextVisit(p, rooms, now)) return false;
    this.refresh(p, now);
    return true;
  }

  command(id: string, instruction: Instruction) {
    const p = this.team.find((actor) => actor.id === id);
    if (!p) return false;
    const type = instruction.type,
      now = this.time ?? 0;
    if (type === "airlock" && this.team.some((q) => q !== p && q.order?.type === "airlock"))
      return false;
    let target: string | undefined;
    switch (instruction.type) {
      case "sit":
        target = this.seatId(instruction.seat);
        if (!this.chair(target) || this.reserved(target, p)) return false;
        break;
      case "move": {
        const busy = this.occupied(p);
        const deployed = this.deployed(p);
        target = this.routes.closest(
          instruction.x,
          instruction.z,
          (point) => busy.every((b) => length(b, point) > 0.591),
          deployed,
        );
        break;
      }
      case "post":
        if (!this.ids.has(instruction.roomId)) return false;
        target = this.sharedPost(p, instruction.roomId);
        if (target && this.chair(target) && this.reserved(target, p)) return false;
        break;
      case "rest":
        target = p.active ? p.post : sleeping(p.target) ? p.target : this.leisure(p);
        break;
      case "airlock":
        target = this.routes.has("room22") ? "room22" : "port2";
        break;
      case "resume":
        target = p.post;
        break;
    }
    if (!target || !this.routes.has(target)) return false;
    if (!this.routes.path(p.site, target).length) {
      this.routes.discard(target);
      return false;
    }
    this.releaseActivity(p);
    this.invited = this.invited.filter((q) => q !== id);
    const old = p.order?.target;
    if (old && old !== p.site && old !== p.leg?.to) this.routes.discard(old);
    p.order =
      type === "resume" || (type === "rest" && sleeping(target))
        ? undefined
        : { type, target, expires: type === "rest" ? now + (p.active ? 4 : 120) : Infinity };
    this.refresh(p, now);
    return true;
  }
  remove(id: string) {
    this.roster.remove(id);
    this.invited = this.invited.filter((q) => q !== id);
    const index = this.team.findIndex((p) => p.id === id);
    if (index >= 0) {
      const p = this.team[index]!;
      this.clear(p);
      this.team.splice(index, 1);
    }
  }
  recruit(id: string) {
    return this.roster.recruit(id);
  }
  // A late frame advances by events (arrival, sleep end, next appointment),
  // not by replaying every animation frame in a four-hour game day.
  advance(
    time: number,
    mode: Duty = "work",
    workingIds?: ReadonlySet<string>,
    rosterIds?: ReadonlySet<string>,
    life?: LifeSnapshot,
  ) {
    if (!Number.isFinite(time)) return;
    this.syncRoster(rosterIds);
    this.life(life);
    const gap = this.time !== undefined && time - this.time > UNWATCHED_SECONDS;
    // As at the opening, nobody walks here from where they were last seen: the old places hold nothing.
    if (gap)
      for (const p of this.team) {
        this.arrive(p, p.post);
        p.target = p.post;
        p.fresh = true;
      }
    const back = this.time !== undefined && time < this.time;
    const first = this.time === undefined || back || gap;
    let now = first ? Math.max(0, time) : this.time!;
    for (const p of this.team) {
      const active = mode === "work" && (!workingIds || workingIds.has(p.id));
      const hasTask = active && !!workingIds?.has(p.id);
      if (first || p.fresh || p.active !== active || p.hasTask !== hasTask) {
        p.hasTask = hasTask;
        if (back) {
          p.missed = 0;
          p.wakeBy = Infinity;
        }
        if (active && p.order?.type === "rest") p.order = undefined;
        p.active = active;
        this.refresh(p, now, first || p.fresh);
        // An order and an invitation last: their holder is there already.
        if (gap && (p.order || p.meeting)) this.arrive(p, p.target);
        p.fresh = false;
      }
    }
    this.time = Math.max(0, time);
    while (true) {
      for (const p of this.team) {
        if (p.leg && p.leg.elapsed >= duration(p.leg) - EPSILON)
          this.arrive(p, p.leg.to, p.leg.final);
        if (p.leg && p.redirecting && p.leg.to !== p.target) this.redirect(p);
        if (p.tour) {
          if (!p.leg && p.site === p.tour.target) p.tour.pauseUntil ??= now + 2.8;
          if ((p.tour.pauseUntil ?? p.tour.deadline) <= now + EPSILON) {
            const queue = p.tour.rooms;
            this.releaseActivity(p);
            this.nextVisit(p, queue, now);
            this.refresh(p, now);
          }
        }
        const caughtUp =
          !p.active &&
          !p.lifeKey &&
          (!p.order || p.order.type === "post") &&
          sleeping(p.target) &&
          p.period.activity !== "sleep" &&
          p.missed <= EPSILON;
        if (p.due <= now + EPSILON || caughtUp || (sleeping(p.target) && p.wakeBy <= now + EPSILON))
          this.refresh(p, now + EPSILON);
      }
      let next = time;
      this.traffic.release(this.team, now);
      for (const p of this.team) {
        next = Math.min(next, p.due, p.tour?.pauseUntil ?? p.tour?.deadline ?? Infinity);
        if (p.leg) {
          next = Math.min(next, now + duration(p.leg) - p.leg.elapsed);
          if (p.redirecting) next = Math.min(next, now + 0.13);
        } else if (p.site !== p.target) next = Math.min(next, Math.max(now + 0.12, p.retryAt ?? 0));
        else if (sleeping(p.site)) {
          if (!Number.isFinite(p.wakeBy)) p.wakeBy = now + SLEEP_SECONDS;
          next = Math.min(next, p.wakeBy);
          if (p.period.activity !== "sleep" && p.missed > EPSILON) next = Math.min(next, now + p.missed);
        }
      }
      if (now >= time - EPSILON) break;
      const dt = Math.max(EPSILON, next - now);
      now += dt;
      for (const p of this.team) {
        const asleep = !p.leg && sleeping(p.site);
        if (p.period.activity === "sleep" && p.wakeBy > now - EPSILON && !asleep)
          p.missed = Math.min(SLEEP_SECONDS, p.missed + dt);
        else if (p.period.activity !== "sleep" && asleep) p.missed = Math.max(0, p.missed - dt);
        if (p.leg) {
          p.leg.elapsed += dt;
          step(p.leg, p.state);
        }
      }
    }
    for (const p of this.team) {
      const s = p.state;
      const held = p.order && !p.leg && p.site === p.order.target;
      const fixed = !p.meeting && !p.tour && (!p.order || p.order.type === "post");
      s.meeting = !!p.meeting && !p.leg && p.site === p.meeting;
      s.onDuty = p.active && fixed;
      s.working = s.onDuty && !p.leg && p.site === p.target;
      const shared = p.id !== p.role || (p.post !== posts[p.role] && p.post !== "range");
      s.desk = s.onDuty && s.site === p.target && s.site === p.taskSeat;
      s.assigned =
        s.onDuty &&
        s.site === p.target &&
        (p.role === "diner" || (s.site !== p.post && !s.desk) || shared);
      s.meal =
        !p.meeting && !p.tour && !p.active && eating(p.period.activity) && p.order?.type !== "sit";
      const previous =
        p.leg && p.leg.elapsed < p.leg.leave
          ? p.leg.before
          : !p.leg && p.target !== p.site
            ? p.prior
            : undefined;
      s.finishing = previous?.working;
      if (previous) {
        s.assigned = previous.assigned;
        s.desk = previous.desk;
        s.onDuty = previous.onDuty;
        s.meal = previous.meal;
      }
      s.awake = sleeping(s.site) && p.target !== s.site;
      const desire = this.desire(p, false);
      const person = this.lives.get(p.id);
      this.hands(p, person);
      s.lifeDriven = !!desire && !desire.sleep;
      s.carry = p.hand ? this.things.get(p.hand)?.kind : undefined;
      s.chore = undefined;
      if (s.lifeDriven && person) {
        s.meal = person.activity === "eat";
        const surface = person.step?.surface ? this.surfaces.get(person.step.surface) : undefined;
        const still = !p.leg && p.site === p.target && !this.chair(p.site);
        if (person.activity === "evacuate") {
          // No household gestures: just walk, with whatever is in the hands.
        } else if (person.step?.kind === "give" && still) s.chore = { kind: "give", top: 1.05 };
        else if (still && this.receiving(p)) s.chore = { kind: "take", top: 1 };
        else if (surface && !person.step?.seat && !p.leg && p.site === p.target && !this.chair(p.site)) {
          const named = person.step!.kind;
          const kind =
            named !== "go" && named !== "wait"
              ? named
              : person.activity === "wash" || person.activity === "tidy"
                ? person.activity
                : "stand";
          const locker = surface.kind === "locker";
          const slot = this.slot(surface, 0);
          s.chore = locker
            ? { kind: kind === "pick" || kind === "put" || kind === "use" ? "open" : kind, top: 0.5 }
            : {
                kind,
                top: slot?.y ?? 0.9,
                reach: slot ? length(s, slot) : undefined,
                // In cabin 01 the item slot lies at the basin bottom.
                rim: this.routes.starter01 && surface.kind === "sink" ? 0.907 : undefined,
              };
        }
      }
      const kindNow: Activity = s.lifeDriven
        ? person!.activity === "eat"
          ? "lunch"
          : person!.activity === "drink"
            ? "tea"
            : p.period.activity
        : p.period.activity;
      s.task = p.meeting
        ? s.meeting
          ? "На совещании"
          : "Идёт на совещание"
        : p.tour
          ? "Обходит корабль"
          : s.awake
            ? "Встаёт"
            : p.yieldFor
              ? "Освобождает проход"
              : p.leg && p.leg.elapsed < 0
                ? sleeping(p.site)
                  ? "Встаёт"
                  : "Пропускает коллегу"
                : !p.leg && p.site !== p.target
                  ? "Ждёт у прохода"
                  : s.working
                    ? s.desk && p.site === "helm"
                      ? busy.mira
                      : s.desk
                        ? "Работает за столом"
                        : p.site.startsWith("council")
                          ? "На совете командиров"
                          : p.site !== p.post
                            ? "Работает на посту"
                            : shared && p.id !== "diner"
                              ? "Работает с планшетом"
                              : p.site === "kettle"
                                ? "Готовит чай"
                                : busy[p.role]
                    : held && p.order!.type === "sit"
                      ? this.seatActivity(p.site)
                      : held && p.order!.type === "airlock"
                        ? "У шлюза"
                        : held && p.order!.type === "move"
                          ? "Ждёт приказа"
                          : p.leg
                            ? this.moving(p)
                            : note(s.site, kindNow);
    }
  }
  private seatActivity(id: string) {
    switch (this.chair(id)?.kind) {
      case "pilot":
        return "В кресле пилота";
      case "table":
        return this.routes.starter01 ? "Сидит за столом" : "Сидит за столом · пьёт чай";
      case "council":
        return "На совете командиров";
      case "bench":
        return "Отдыхает на диване";
      default:
        return "Сидит за столом";
    }
  }
  private moving(p: Person) {
    const leg = p.leg!;
    if (leg.elapsed < leg.leave && sleeping(leg.from)) return "Встаёт";
    if (leg.elapsed < leg.leave && this.chair(leg.from)) return "Встаёт";
    if (leg.to.startsWith("council")) return "Идёт на совет";
    if (p.taskSeat === leg.to)
      return leg.elapsed > leg.leave + leg.span ? "Садится" : "Возвращается на пост";
    if (p.order?.type === "sit") return leg.elapsed > leg.leave + leg.span ? "Садится" : "Идёт к месту";
    if (leg.to === "room22" || leg.to === "port2") return "Идёт к шлюзу";
    if (p.active && p.target === (p.order?.type === "post" ? p.order.target : p.post))
      return "Возвращается на пост";
    if (leg.to.startsWith("spot")) return "Следует к месту";
    if (leg.elapsed > leg.leave + leg.span && sleeping(leg.to)) return "Укладывается спать";
    if (seated(leg.to)) return p.period.activity === "tea" ? "Идёт пить чай" : "Идёт к столу";
    if (sleeping(leg.to)) return "Идёт отдыхать";
    return "Гуляет по кораблю";
  }
  poses() {
    return this.team.map((p) => p.state);
  }
  report(language: Language = "en", cast?: Cast): CrewReport[] {
    return this.team.map(({ id, role, state: s, leg, order, site }) => ({
      id,
      name: cast?.[id]?.name || personName(id, id === role ? names[role] : id, language),
      room: roomName(s.room, language),
      action: actionName(s.task, language),
      working: s.working,
      readyToExit: order?.type === "airlock" && !leg && site === order.target,
      level: this.lives.get(id)?.progress?.level,
    }));
  }
}
