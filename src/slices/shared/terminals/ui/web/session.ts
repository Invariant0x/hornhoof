import type { Connection, Directory, Machine, Member } from "@contract";

export type Assignment = Readonly<{ memberId: string }>;
export type Size = { cols: number; rows: number };
export type TerminalInput = ({ type: "resize" } & Size) | { type: "input"; data: string };
/** What the server says about the agent behind the terminal. */
export type Screen = Readonly<{
  /** The server lets this viewer type. */
  write: boolean;
  model?: string;
  effort?: string;
  /** Why somebody has to know (`sign_in`, `question`, `client`, or why it was not opened). */
  why?: string;
  /** The same in the client's own words. */
  said?: string;
}>;
/** What stands on the screen; `opening`, `reconnecting`, `denied` and `failed` are the viewer's own. */
export type Phase =
  | "opening"
  | "starting"
  | "live"
  | "owner-action"
  | "stopped"
  | "paused"
  | "unavailable"
  | "reconnecting"
  | "denied"
  | "failed";
export type TerminalFrame =
  | { type: "mirror"; state: Phase; screen: Screen }
  /** The view was opened anew and starts with a full redraw: forget the previous one. */
  | { type: "reset" }
  | { type: "data"; data: string }
  /** The link dropped; the channel is retrying on its own. */
  | { type: "reconnecting"; attempt: number }
  /** `denied`: the server refused what was typed, typing is off until a new view. `lost`: typed keys did not reach
   * the terminal; `limit`: the same, at the subscription's threshold; `delivered`: keys reach it again. */
  | { type: "input"; state: "denied" | "lost" | "limit" | "delivered" }
  | { type: "refused" };

export type TerminalChannel = Readonly<{
  assignment: Assignment;
  attach: (
    size: Size,
    receive: (frame: TerminalFrame) => void,
  ) => {
    send: (frame: TerminalInput) => void;
    dispose: () => void;
  };
}>;

export type Access = {
  member: Member;
  subscription: Connection;
  owner: Member;
  machine: Machine;
  key: string;
};
type Blocked = {
  name: string;
  reason:
    | "missing"
    | "agentsOnly"
    | "noSubscription"
    | "disabled"
    | "noOwner"
    | "noMachine"
    | "wrongMachine"
    | "offline"
    | "noProfile";
};

function unique<T extends { id: string }>(list: T[], id?: string) {
  if (!id?.trim()) return;
  const found = list.filter((item) => item.id === id);
  return found.length === 1 ? found[0] : undefined;
}

export function resolve(
  directory?: Directory,
  memberId?: string,
): Access | Blocked {
  const member = directory && unique(directory.members, memberId);
  if (!directory || !member) return { name: "", reason: "missing" };
  const name = member.name;
  if (member.kind !== "agent") return { name, reason: "agentsOnly" };
  const subscription = unique(directory.subscriptions, member.subscriptionId);
  if (!subscription) return { name, reason: "noSubscription" };
  if (!subscription.enabled) return { name, reason: "disabled" };

  const { id, ownerId, machineId, profileId, provider } = subscription;
  const owner = unique(directory.members, ownerId);
  if (owner?.kind !== "human") return { name, reason: "noOwner" };
  const machine = unique(directory.machines, machineId);
  if (!machine) return { name, reason: "noMachine" };
  if (member.machineId && member.machineId !== machineId) return { name, reason: "wrongMachine" };
  if (!machine.online) return { name, reason: "offline" };
  if (!provider.trim() || !profileId?.trim()) return { name, reason: "noProfile" };

  return {
    member,
    owner,
    subscription,
    machine,
    key: JSON.stringify([
      member.id,
      id,
      ownerId,
      provider,
      profileId,
      machineId,
      member.model,
      member.effort,
    ]),
  };
}

/**
 * The assignment a change is told against: the one the terminal showed first of this member. Another member opened on
 * the same page is another console, not a change of this one.
 */
export const shownFirst = (first: Access | undefined, now: Access) => (first?.member.id === now.member.id ? first : now);

/** `typing`: keys go to the terminal now. `lost`: some typed keys did not reach it; `limited`: they were refused at
 * the subscription's threshold. */
export type View = Readonly<{ phase: Phase; screen?: Screen; attempt?: number; typing?: boolean; lost?: boolean; limited?: boolean }>;

export function subscribe(
  channel: TerminalChannel,
  size: Size,
  write: (data: string) => void,
  change: (view: View) => void,
  reset: () => void,
) {
  let alive = true;
  let screen: Screen | undefined;
  let phase: Phase = "opening";
  let denied = false;
  let lost = false;
  let limited = false;
  let attachment: ReturnType<TerminalChannel["attach"]> | undefined;
  function stop() {
    alive = false;
    const previous = attachment;
    attachment = undefined;
    previous?.dispose();
  }
  function show(next: Phase, attempt?: number) {
    phase = next;
    // Whoever may type has the terminal as it is, whatever its state is called.
    const typing = screen?.write === true && !denied;
    change({ phase: next, screen, attempt, typing, lost: lost || undefined, limited: limited || undefined });
  }
  attachment = channel.attach(size, (frame) => {
    if (!alive) return;
    switch (frame.type) {
      case "mirror":
        screen = frame.screen;
        show(frame.state);
        break;
      case "reset":
        reset();
        break;
      case "data":
        write(frame.data);
        break;
      case "reconnecting":
        show("reconnecting", frame.attempt);
        break;
      case "input":
        if (frame.state === "denied") denied = true;
        else {
          lost = frame.state === "lost";
          limited = frame.state === "limit";
        }
        show(phase);
        break;
      case "refused":
        stop();
        show("denied");
        break;
    }
  });
  return {
    resize(next: Size) {
      if (alive) attachment?.send({ type: "resize", ...next });
    },
    /** What the owner typed, as the emulator gave it. Nothing is kept for later. */
    type(data: string) {
      if (alive && data) attachment?.send({ type: "input", data });
    },
    dispose: stop,
  };
}

/** Tells the host what the terminal shows, once per change. The handler is looked up at call time, so replacing it
 * never restarts anything. */
export function announcer(handler: () => ((state: Phase) => void) | undefined) {
  let told: Phase | undefined;
  return (view: View) => {
    if (view.phase === told || !view.screen) return;
    told = view.phase;
    handler()?.(view.phase);
  };
}
