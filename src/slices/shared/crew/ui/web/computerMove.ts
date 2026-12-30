import { useRef } from "react";
import type { Connection, CrewPanelProps, Directory, Member } from "@contract";
import { providerId, PROVIDER_NAMES } from "./catalog";
import { isOwn, submit } from "./connectionFlow";
import { bindMember, connectionFor, machineFor, put, resetSettings } from "./directory";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { useCopy } from "#locale";
import { groupOf, sameSubscription } from "./entries";
import { profileCopy } from "./profileCopy";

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

export type Move = { latest: () => Options; words: CrewWords; modelReset: string };

const fill = (text: string, name: string) => text.replace("{name}", name);

/** A sign-in or a key is not carried between computers: the ordinary window, on that computer. When it is done the
 * agent named sits there. */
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

/** F98: an agent dragged to another computer. */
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
  signInThere(move, sub, to, computer, person.id);
}

/** F100: the «+» of a subscription: it is to work on `to` as well. */
export function addComputer(move: Move, from: Connection, to: string) {
  const computer = move.latest().data.machines.find((m) => m.id === to)?.name;
  if (computer && from.profileId && from.machineId) signInThere(move, from, to, computer);
}

export function useComputerMove(options: Options) {
  const words = useCrewCopy();
  const { modelReset } = useCopy(profileCopy);
  const latest = useRef(options);
  latest.current = options;
  const move: Move = { latest: () => latest.current, words, modelReset };
  return {
    carry: (person: Member, to: string) => moveAgent(move, person, to),
    add: (sub: Connection, to: string) => addComputer(move, sub, to),
  };
}
export type ComputerMove = ReturnType<typeof useComputerMove>;
