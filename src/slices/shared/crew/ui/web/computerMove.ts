import { useEffect, useRef, useState } from "react";
import { api, apiCode } from "#api";
import type { Connection, CrewPanelProps, Directory, Member } from "@contract";
import { providerId, PROVIDER_NAMES, uid } from "./catalog";
import { captain, submit } from "./connectionFlow";
import { assignedTo, bindMember, connectionFor, machineFor, put, resetSettings } from "./directory";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { useCopy } from "#locale";
import { sameSubscription } from "./entries";
import { profileCopy } from "./profileCopy";

/** A sign-in that renews itself while it is used lives on one computer: it is not copied for one of several agents. */
const ROTATES = ["ChatGPT", "Codex", "Antigravity", "Kimi"];
const RETRY = 5000;

export type Moving = Readonly<Record<string, { to: string; waiting: boolean }>>;

type Options = {
  data: Directory;
  change: (next: Directory, notice: string) => Promise<boolean | undefined>;
  say: (notice: string) => void;
  /** Says it and leaves it there until it is closed or another screen is opened. */
  stay: (notice: string) => void;
  onLive?: CrewPanelProps["onLive"];
  canLink?: boolean;
};

const fill = (text: string, name: string) => text.replace("{name}", name);

function refusal(error: unknown, words: CrewWords, computer: string, source: string) {
  const code = apiCode(error);
  if (code === "key-refused") return fill(words.moveKeyRefused, computer);
  if (code === "no-connection") return fill(words.moveNoConnection, computer);
  if (code === "local-address") return fill(words.moveLocalAddress, source);
  if (code === "machine-offline") return fill(words.moveOffline, computer);
  if (code === "machine-update") return fill(words.moveOutdated, computer);
  return fill(words.moveFailed, computer);
}

export type Move = {
  latest: () => Options;
  words: CrewWords;
  modelReset: string;
  /** What the card shows while the move is under way; nothing when it is over. */
  mark: (id: string, value?: Moving[string]) => void;
  /** Whether the screen is still open: a move goes on only while it is. */
  open: () => boolean;
};

/** Asks again while the computer is busy with something else; nothing comes back once the screen is closed. */
async function whenFree<T>(move: Move, path: string, body: string, waiting?: () => void) {
  for (;;) {
    try {
      return await api<T>(path, { method: "POST", body });
    } catch (error) {
      if (apiCode(error) !== "busy") throw error;
    }
    waiting?.();
    await new Promise((done) => setTimeout(done, RETRY));
    if (!move.open()) return;
  }
}

/** The copy of the sign-in on the other computer. A turn in progress is waited for. Nothing is answered once the screen
 * is closed: what it knows of the crew is old by then, and written it would take newer changes back. */
async function copy(move: Move, sub: Connection, to: string, person?: Member) {
  const body = JSON.stringify({ from: sub.machineId, to, profileId: sub.profileId });
  const waiting = () => move.mark(person?.id ?? sub.id, { to, waiting: true });
  const answer = await whenFree<{ profileId: string }>(move, "/api/shared/machines/sign-in", body, waiting);
  return move.open() ? answer?.profileId : undefined;
}

/** F100: `sub` as part of `group`, so that the record written beside it is the same subscription. */
const joined = (list: Connection[], sub: Connection, group?: string) =>
  list.map((s) => (group && s.id === sub.id ? { ...s, group } : s));

/** The record as it is now: it may have been changed, or taken away, while the computer was waited for. */
const current = (data: Directory, sub: Connection) =>
  data.subscriptions.find((s) => s.id === sub.id && s.machineId === sub.machineId);

/** A sign-in that rotates is not carried while it stays where it is: the ordinary sign-in window, on that computer. */
function signInThere(move: Move, sub: Connection, to: string, computer: string, targetMemberId?: string) {
  const { words } = move;
  const { data, say, onLive, canLink } = move.latest();
  const window = { data, onLive, canLink, targetMemberId, locked: false, cancel() {} };
  const id = providerId(sub.provider);
  const provider = id ? PROVIDER_NAMES[id] : sub.provider;
  const record = { name: sub.name, provider, ownerId: sub.ownerId, group: sub.group ?? sub.id };
  const issue = submit(window, record, to);
  say(fill(issue ? words.moveFailed : words.moveOwnSignIn, computer));
}

function refused(move: Move, error: unknown, sub: Connection, computer: string) {
  const from = move.latest().data.machines.find((m) => m.id === sub.machineId);
  const source = from?.name ?? sub.machineId!;
  // Either of the two may be the one that does not answer.
  const away = from?.online === false && apiCode(error) === "machine-offline";
  move.latest().say(refusal(error, move.words, away ? source : computer, source));
}

/** The agent is bound to the record that will serve it, and the sentence that says who works where now. */
function bind(move: Move, data: Directory, person: Member, sub: Connection, next: Connection, alone: boolean, computer: string) {
  const bound = bindMember(person, next, sub);
  const id = providerId(sub.provider);
  const sentence = (alone ? move.words.moveDone : move.words.moveShared)
    .replace("{provider}", id ? PROVIDER_NAMES[id] : sub.provider)
    .replace("{computer}", computer)
    .replace("{name}", person.name);
  const said = sentence + (resetSettings(person, bound) ? " · " + move.modelReset : "");
  return { members: put(data.members, bound), said };
}

/** The record: the agent is bound over there; the copy nobody works on any more is taken off. */
async function settle(move: Move, memberId: string, from: Connection, to: string, profileId: string, computer: string) {
  const { data, change, say, stay } = move.latest();
  const person = data.members.find((m) => m.id === memberId);
  const sub = current(data, from);
  if (!person || !sub || person.subscriptionId !== sub.id) return;
  const alone = assignedTo(data, sub.id).length === 1;
  const twin = data.subscriptions.find((s) => s.machineId === to && s.profileId === profileId);
  const own = { name: sub.name, provider: sub.provider, ownerId: sub.ownerId, enabled: sub.enabled };
  const found: Connection = twin
    ? { ...twin, enabled: twin.enabled || sub.enabled }
    : { ...(alone ? sub : own), id: alone ? sub.id : uid(), machineId: to, profileId };
  // F100: a sign-in that stays on both computers is one subscription.
  const group = alone ? undefined : (sub.group ?? sub.id);
  const next = group ? { ...found, group } : found;
  const marked = joined(data.subscriptions, sub, group);
  const rest = alone && next.id !== sub.id ? marked.filter((s) => s.id !== sub.id) : marked;
  const { members, said } = bind(move, data, person, sub, next, alone, computer);
  const kept = await change({ ...data, subscriptions: put(rest, next), members }, said);
  if (!kept) return;
  stay(said);
  if (!alone) return;
  try {
    const body = JSON.stringify({ machine: sub.machineId, profileId: sub.profileId });
    await api("/api/shared/machines/sign-in/release", { method: "POST", body });
  } catch {
    const before = data.machines.find((m) => m.id === sub.machineId)?.name ?? sub.machineId!;
    say(fill(move.words.moveStayed, before));
  }
}

/** F98: an agent dragged to another computer takes its subscription along. */
export async function moveAgent(move: Move, person: Member, to: string) {
  const { words } = move;
  const { data, say } = move.latest();
  const sub = connectionFor(data, person);
  const computer = data.machines.find((m) => m.id === to)?.name;
  if (!computer || machineFor(data, person)?.id === to) return;
  if (!sub?.profileId || !sub.machineId || sub.machineId === to) return say(words.moveNoSignIn);
  // F100: the subscription is already on that computer: the agent is bound to it there, and nothing is carried.
  const there = data.subscriptions.find(
    (s) => s.machineId === to && s.profileId && s.enabled && sameSubscription(s, sub),
  );
  if (there) {
    const { change, stay } = move.latest();
    const { members, said } = bind(move, data, person, sub, there, false, computer);
    if (await change({ ...data, members }, said)) stay(said);
    return;
  }
  // F98: another person's subscription is not moved without them. Said before anything of the sign-in leaves.
  if (sub.ownerId !== captain(data)?.id) return say(words.moveForeign);
  // Only a subscription that goes as a whole takes its reserve along, and the record wants both on one computer.
  const paired = !!sub.reserveId || data.subscriptions.some((s) => s.reserveId === sub.id);
  if (paired && assignedTo(data, sub.id).length === 1) return say(words.moveReserve);
  if (ROTATES.includes(sub.provider) && assignedTo(data, sub.id).length > 1)
    return signInThere(move, sub, to, computer, person.id);
  move.mark(person.id, { to, waiting: false });
  try {
    const profileId = await copy(move, sub, to, person);
    if (profileId) await settle(move, person.id, sub, to, profileId, computer);
  } catch (error) {
    refused(move, error, sub, computer);
  } finally {
    move.mark(person.id);
  }
}

/** F100: the «+» of a subscription: it is to work on `to` as well. The same rules as a move that leaves it where it is. */
export async function addComputer(move: Move, from: Connection, to: string) {
  const { words } = move;
  const { data, stay } = move.latest();
  const computer = data.machines.find((m) => m.id === to)?.name;
  if (!computer || !from.profileId || !from.machineId) return;
  if (ROTATES.includes(from.provider)) return signInThere(move, from, to, computer);
  move.mark(from.id, { to, waiting: false });
  stay(fill(words.connecting, computer));
  try {
    const profileId = await copy(move, from, to);
    const { data, change, stay } = move.latest();
    const sub = current(data, from);
    if (!profileId || !sub) return stay("");
    const group = sub.group ?? sub.id;
    const own = { name: sub.name, provider: sub.provider, ownerId: sub.ownerId, enabled: sub.enabled };
    const there = data.subscriptions.find((s) => s.machineId === to && s.profileId === profileId);
    const next = { ...(there ?? { ...own, id: uid(), machineId: to, profileId }), group };
    next.enabled ||= sub.enabled;
    const said = words.added + " · " + computer;
    const subscriptions = put(joined(data.subscriptions, sub, group), next);
    if (await change({ ...data, subscriptions }, said)) stay(said);
  } catch (error) {
    refused(move, error, from, computer);
  } finally {
    move.mark(from.id);
  }
}

export function useComputerMove(options: Options) {
  const words = useCrewCopy();
  const { modelReset } = useCopy(profileCopy);
  const [moving, setMoving] = useState<Moving>({});
  const latest = useRef(options);
  latest.current = options;
  const open = useRef(true);
  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);
  const move: Move = {
    latest: () => latest.current,
    words,
    modelReset,
    mark: (id, value) =>
      setMoving((all) => {
        const rest = Object.fromEntries(Object.entries(all).filter(([key]) => key !== id));
        return value ? { ...rest, [id]: value } : rest;
      }),
    open: () => open.current,
  };
  const carry = (person: Member, to: string) => (moving[person.id] ? undefined : moveAgent(move, person, to));
  const add = (sub: Connection, to: string) => (moving[sub.id] ? undefined : addComputer(move, sub, to));
  return { moving, carry, add };
}
export type ComputerMove = ReturnType<typeof useComputerMove>;
