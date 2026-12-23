import type { Connection, Directory, Machine, Member, TerminalLaneKind, TerminalLaneState } from "@contract";

// A host may supply an already authorised V2 view. The terminal never chooses
// a provider, builds a URL, requests a credential or reconnects on its own.
export type Assignment = Readonly<{
  memberId: string;
  subscriptionId: string;
  ownerId: string;
  provider: string;
  machineId: string;
  profileId?: string;
  model?: string;
  effort?: Member["effort"];
}>;
export type Size = { cols: number; rows: number };
/** `paste`: raw clipboard text of several lines or with control characters; the server sets its boundaries. */
export type TerminalInput = ({ type: "resize" } & Size) | { type: "input"; data: string; paste?: true };
export type AttachOptions = Readonly<{
  takeover?: boolean;
}>;
/** What the server reports about the console on screen (never what was asked for). */
export type Screen = Readonly<{
  cols: number;
  rows: number;
  historyLines: number;
  /** Absent only when the console is held elsewhere and the server has never named its CLI. */
  kind?: TerminalLaneKind;
  model?: string;
  effort?: string;
  machineId?: string;
  busy: boolean;
  /** The server lets this viewer type into the console (the local owner, nobody else). */
  write?: boolean;
  /** `unavailable` after a start: the machine code of why it failed (never text from the CLI). */
  reason?: string;
  /** `owner-action`: the kind of decision the CLI waits for (`login`: the sign-in has ended). */
  ownerAction?: string;
}>;
export type TerminalFrame =
  /** Lane state with the confirmed screen; sent before the data it describes. */
  | { type: "mirror"; state: TerminalLaneState; screen: Screen }
  /** A fresh attach starts with a full redraw: forget the previous one. */
  | { type: "reset" }
  | { type: "data"; data: string }
  /** The link dropped; the channel is retrying on its own. */
  | { type: "reconnecting"; attempt: number; delayMs: number }
  /** `denied`: the server refused what was typed, the console stays visible, typing is off until a new view.
   * `lost`: typed keys did not reach the console; `limit`: the same, at the project's subscription threshold;
   * `delivered`: keys reach it again. */
  | { type: "input"; state: "denied" | "lost" | "limit" | "delivered" }
  | { type: "refused" | "failed" };

export type TerminalChannel = Readonly<{
  assignment: Assignment;
  activation: string;
  attach: (
    size: Size,
    receive: (frame: TerminalFrame) => void,
    options?: AttachOptions,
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
    | "noProfile"
    | "mismatch";
};

function unique<T extends { id: string }>(list: T[], id?: string) {
  if (!id?.trim()) return;
  const found = list.filter((item) => item.id === id);
  return found.length === 1 ? found[0] : undefined;
}

export function resolve(
  directory?: Directory,
  memberId?: string,
  channel?: TerminalChannel,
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

  if (channel) {
    const a = channel.assignment;
    if (
      !a ||
      !channel.activation?.trim() ||
      member.id !== a.memberId ||
      id !== a.subscriptionId ||
      ownerId !== a.ownerId ||
      machine.id !== a.machineId ||
      provider !== a.provider ||
      !a.profileId?.trim() ||
      (a.profileId !== undefined && profileId !== a.profileId) ||
      (a.model !== undefined && member.model !== a.model) ||
      (a.effort !== undefined && member.effort !== a.effort)
    ) {
      return { name, reason: "mismatch" };
    }
  }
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
      channel?.assignment.effort,
      channel?.activation,
    ]),
  };
}

/** Lane states from the server plus the three the viewer itself can be in. */
export type Phase = TerminalLaneState | "opening" | "reconnecting" | "denied" | "failed";
/** `typing`: keys go to the console now (the server allows it, the lane is live, nothing refused). */
/** `lost`: some typed keys did not reach the console; `limited`: they were refused at the subscription threshold. */
export type View = Readonly<{ phase: Phase; screen?: Screen; attempt?: number; typing?: boolean; lost?: boolean; limited?: boolean }>;

export function subscribe(
  channel: TerminalChannel,
  size: Size,
  write: (data: string) => void,
  change: (view: View) => void,
  reset: () => void,
  options?: AttachOptions,
) {
  let alive = true;
  let ready = false;
  let screen: Screen | undefined;
  let latestSize = size;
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
    const typing = screen?.write === true && (next === "live" || next === "owner-action") && !denied;
    change({ phase: next, screen, attempt, typing, lost: lost || undefined, limited: limited || undefined });
  }
  attachment = channel.attach(
    size,
    (frame) => {
      if (!alive) return;
      switch (frame.type) {
        case "mirror":
          screen = frame.screen;
          if (!ready) {
            ready = true;
            if (latestSize !== size) attachment?.send({ type: "resize", ...latestSize });
          }
          show(frame.state);
          break;
        case "reset":
          reset();
          break;
        case "data":
          if (ready && frame.data) write(frame.data);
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
        case "failed":
          stop();
          show("failed");
          break;
      }
    },
    options?.takeover ? { takeover: true } : undefined,
  );
  // An injected adapter is allowed to refuse the view synchronously.
  if (!alive) stop();
  return {
    resize(next: Size) {
      latestSize = next;
      if (alive && ready) attachment?.send({ type: "resize", ...next });
    },
    /** What the owner typed, as the emulator gave it. Nothing is kept for a later connection. */
    type(data: string) {
      if (alive && ready && data) attachment?.send({ type: "input", data });
    },
    paste(data: string) {
      if (alive && ready && data) attachment?.send({ type: "input", data, paste: true });
    },
    dispose: stop,
  };
}

const lanes: ReadonlySet<string> = new Set<TerminalLaneState>([
  "starting",
  "owner-action",
  "live",
  "no-lane",
  "busy-elsewhere",
  "paused",
  "revoked",
  "stopped",
  "unavailable",
]);
export type StateHandler = (state: TerminalLaneState, screen?: Pick<Screen, "model" | "effort">) => void;

/** Tells the host what the server said about the lane, once per change of state, model or effort.
 * The handler is looked up at call time, so replacing it never restarts anything. */
export function announcer(handler: () => StateHandler | undefined) {
  let told = "";
  return (view: View) => {
    if (!lanes.has(view.phase)) return;
    const key = [view.phase, view.screen?.model, view.screen?.effort].join("|");
    if (key === told) return;
    told = key;
    handler()?.(view.phase as TerminalLaneState, { model: view.screen?.model, effort: view.screen?.effort });
  };
}
