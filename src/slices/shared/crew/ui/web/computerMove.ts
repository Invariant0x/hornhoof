import { useEffect, useRef } from "react";
import { api, apiCode, randomId } from "#api";
import type { Connection, CrewPanelProps, Directory, Member } from "@contract";
import { providerId, PROVIDER_NAMES } from "./catalog";
import { isOwn, submit } from "./connectionFlow";
import { assignedTo, bindMember, connectionFor, machineFor, put, resetSettings } from "./directory";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { useCopy } from "#locale";
import { groupOf, sameSubscription } from "./entries";
import { profileCopy } from "./profileCopy";

const RETRY = 5000;

type Options = {
  data: Directory;
  change: (next: Directory, notice: string) => Promise<boolean | undefined>;
  say: (notice: string) => void;
  /** Says it and leaves it there until it is closed or another screen is opened. */
  stay: (notice: string) => void;
  onLive?: CrewPanelProps["onLive"];
  canLink?: boolean;
  /** Whose subscriptions move: the reader's own; none: the captain. */
  viewer?: string;
};

export type Move = {
  latest: () => Options;
  words: CrewWords;
  modelReset: string;
  /** Whether the screen is still open: a move goes on only while it is. */
  open: () => boolean;
  /** The subscriptions being carried: another drag of one meanwhile does nothing. */
  under: Set<string>;
};

const fill = (text: string, name: string) => text.replace("{name}", name);

/** A sign-in that is not carried: the ordinary window, on that computer. When it is done the agent named sits
 * there. */
function signInThere(move: Move, sub: Connection, to: string, computer: string, targetMemberId?: string) {
  const { words } = move;
  const { data, say, onLive, canLink } = move.latest();
  const window = { data, onLive, canLink, targetMemberId, locked: false, cancel() {} };
  const id = providerId(sub.provider);
  const provider = id ? PROVIDER_NAMES[id] : sub.provider;
  const record = { name: sub.name, provider, ownerId: sub.ownerId, group: groupOf(sub) };
  const issue = submit(window, record, to);
  say(fill(issue ? words.moveFailed : words.moveOwnSignIn, computer));
}

/** The subscription is already signed in where the agent goes: the agent is bound there. */
async function rebind(move: Move, person: Member, sub: Connection, there: Connection, computer: string) {
  const { data, change, stay } = move.latest();
  const bound = bindMember(person, there, sub);
  const id = providerId(sub.provider);
  const said =
    move.words.moveShared
      .replace("{provider}", id ? PROVIDER_NAMES[id] : sub.provider)
      .replace("{computer}", computer)
      .replace("{name}", person.name) + (resetSettings(person, bound) ? " · " + move.modelReset : "");
  if (await change({ ...data, members: put(data.members, bound) }, said)) stay(said);
}

/** F98: whether `sub` goes as a whole when the agent `id` leaves it: nobody else works on it, waits to be hired
 * onto it or returns to it from a reserve, and no reserve needs it there. */
function leaves(data: Directory, sub: Connection, id: string) {
  const members = data.members.filter((m) => m.id !== id);
  return (
    !assignedTo({ ...data, members }, sub.id).length &&
    !members.some((m) => m.homeSubscriptionId === sub.id) &&
    !data.hiring?.some((hire) => hire.person.subscriptionId === sub.id) &&
    !sub.reserveId &&
    !data.subscriptions.some((s) => s.reserveId === sub.id)
  );
}

/** The sign-in on the other computer; a turn under way is waited for. Nothing is answered once the screen is
 * closed: what it knows of the crew is old by then, and written it would take newer changes back. */
async function carry(move: Move, sub: Connection, to: string, memberId?: string) {
  while (move.open()) {
    // Told anew at each attempt: somebody may have been put onto it while the turn was waited for.
    const last = !!memberId && leaves(move.latest().data, sub, memberId);
    const body = JSON.stringify({ from: sub.machineId, to, profileId: sub.profileId, last });
    try {
      const told = await api<{ profileId: string }>("/api/shared/machines/sign-in", { method: "POST", body });
      return move.open() ? { profileId: told.profileId, last } : undefined;
    } catch (error) {
      if (apiCode(error) !== "busy") throw error;
    }
    await new Promise((done) => setTimeout(done, RETRY));
  }
}

/** The copy nobody works on any more is taken off the computer that was left. */
async function takeOff(move: Move, data: Directory, left: Connection) {
  const at = left.machineId!;
  const base = at === "local" ? "/api/shared/providers" : `/api/shared/machines/${encodeURIComponent(at)}/providers`;
  try {
    const body = JSON.stringify({ action: "delete", id: left.profileId });
    await api(base + "/profiles", { method: "POST", body });
  } catch {
    move.latest().say(fill(move.words.moveStayed, data.machines.find((m) => m.id === at)?.name ?? at));
  }
}

/** The record: the agent, when there is one, is bound over there; `+` only adds the computer. */
async function settle(
  move: Move,
  from: Connection,
  to: string,
  { profileId, last }: { profileId: string; last: boolean },
  computer: string,
  memberId?: string,
) {
  const { data, change, say, stay } = move.latest();
  // The record as it is now: it may have been changed, or taken away, while the computer was waited for.
  const sub = data.subscriptions.find((s) => s.id === from.id && s.machineId === from.machineId);
  const person = data.members.find((m) => m.id === memberId);
  if (!sub || (memberId && person?.subscriptionId !== sub.id)) return stay("");
  const alone = !!person && leaves(data, sub, person.id);
  // Given as the only one, and somebody was put onto it meanwhile: it stays with them, or one of the two copies dies.
  if (last && !alone) {
    stay("");
    return say(fill(move.words.moveFailed, computer));
  }
  const twin = data.subscriptions.find((s) => s.machineId === to && s.profileId === profileId);
  const own = { name: sub.name, provider: sub.provider, ownerId: sub.ownerId, enabled: sub.enabled };
  const found: Connection = twin
    ? { ...twin, enabled: twin.enabled || sub.enabled }
    : { ...(alone ? sub : own), id: alone ? sub.id : randomId(), machineId: to, profileId };
  // F100: a sign-in that stays on both computers is one subscription.
  const group = alone ? undefined : groupOf(sub);
  const next = group ? { ...found, group } : found;
  const marked = data.subscriptions.map((s) => (group && s.id === sub.id ? { ...s, group } : s));
  const rest = alone && next.id !== sub.id ? marked.filter((s) => s.id !== sub.id) : marked;
  let members = data.members;
  let said = move.words.added + " · " + computer;
  if (person) {
    const bound = bindMember(person, next, sub);
    const id = providerId(sub.provider);
    members = put(data.members, bound);
    said =
      (alone ? move.words.moveDone : move.words.moveShared)
        .replace("{provider}", id ? PROVIDER_NAMES[id] : sub.provider)
        .replace("{computer}", computer)
        .replace("{name}", person.name) + (resetSettings(person, bound) ? " · " + move.modelReset : "");
  }
  if (!(await change({ ...data, subscriptions: put(rest, next), members }, said))) return;
  stay(said);
  if (alone) await takeOff(move, data, sub);
}

/** The sign-in is carried by the cores; one that cannot be is signed in over there. */
async function transfer(move: Move, sub: Connection, to: string, computer: string, person?: Member) {
  if (move.under.has(sub.id)) return;
  const { data, stay } = move.latest();
  // A copy for one of several is another record, and nobody is put onto one that is off.
  if (person && !sub.enabled && !leaves(data, sub, person.id)) return move.latest().say(move.words.subOff);
  move.under.add(sub.id);
  stay(fill(move.words.connecting, computer));
  try {
    const carried = await carry(move, sub, to, person?.id);
    if (carried) await settle(move, sub, to, carried, computer, person?.id);
  } catch (error) {
    if (!move.open()) return;
    const code = apiCode(error);
    move.latest().stay("");
    if (code === "sign-in-stays") return signInThere(move, sub, to, computer, person?.id);
    const { words } = move;
    const offline = code === "machine-offline";
    // Either of the two may be the one that does not answer.
    const source = move.latest().data.machines.find((m) => m.id === sub.machineId);
    if (offline && source?.online === false) return move.latest().say(fill(words.moveOffline, source.name));
    const why = offline ? words.moveOffline : code === "machine-update" ? words.moveOutdated : words.moveFailed;
    move.latest().say(fill(why, computer));
  } finally {
    move.under.delete(sub.id);
  }
}

/** F98: an agent dragged to another computer takes its subscription along. */
export async function moveAgent(move: Move, person: Member, to: string) {
  const { words } = move;
  const { data, say, viewer } = move.latest();
  const sub = connectionFor(data, person);
  const computer = data.machines.find((m) => m.id === to)?.name;
  if (!computer || machineFor(data, person)?.id === to) return;
  if (!sub?.profileId || !sub.machineId || sub.machineId === to) return say(words.moveNoSignIn);
  const there = data.subscriptions.find(
    (s) => s.machineId === to && s.profileId && s.enabled && sameSubscription(s, sub),
  );
  if (there) return rebind(move, person, sub, there, computer);
  // Another person's subscription is not moved without them.
  if (!isOwn(data, viewer, sub.ownerId)) return say(words.moveForeign);
  await transfer(move, sub, to, computer, person);
}

/** F100: the «+» of a subscription: it is to work on `to` as well. */
export async function addComputer(move: Move, from: Connection, to: string) {
  const computer = move.latest().data.machines.find((m) => m.id === to)?.name;
  if (computer && from.profileId && from.machineId) await transfer(move, from, to, computer);
}

export function useComputerMove(options: Options) {
  const words = useCrewCopy();
  const { modelReset } = useCopy(profileCopy);
  const latest = useRef(options);
  latest.current = options;
  const open = useRef(true);
  const under = useRef(new Set<string>());
  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);
  const move: Move = { latest: () => latest.current, words, modelReset, open: () => open.current, under: under.current };
  return {
    carry: (person: Member, to: string) => moveAgent(move, person, to),
    add: (sub: Connection, to: string) => addComputer(move, sub, to),
  };
}
export type ComputerMove = ReturnType<typeof useComputerMove>;
