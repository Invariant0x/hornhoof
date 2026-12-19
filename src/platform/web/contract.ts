export type Feature = Readonly<{
  id: string;
  title: string;
  endpoint: string;
}>;

export type FlightProps = Partial<Feature> & {
  entered?: boolean;
  paused?: boolean;
  talk?: boolean;
  onTalk?: () => void;
  onFallback?: () => void;
};
export type OfficerProps = Feature & {
  shipName?: string;
  onScreen?: (full: boolean) => void;
  onClose?: () => void;
};
export type BridgeProps = Feature & {
  Flight?: import("react").ComponentType<FlightProps>;
  Officer?: import("react").ComponentType<OfficerProps>;
  connection?: Feature;
};

// Furniture lives in source-room XY metres, before docking rotations.
export type Furnishing = {
  code: number;
  key: string;
  room: number;
  gate: number;
  pivot: [number, number];
  bounds: [number, number, number, number];
  seats: string[];
};
export type FurniturePlacement = {
  code: number;
  room: number;
  x: number;
  y: number;
  turn: number;
  hidden?: boolean;
};
export type FurnitureMove = FurniturePlacement & { source: Furnishing };
/** Placement written by a crew member's own initiative; absent means the captain's. */
export type CrewPlacement = FurniturePlacement & { by?: string };

// Crew life (worlds/ship/routines). Times are life seconds: real unpaused
// seconds of the server simulation. Ship clock = 07:00 + seconds * 6.
// Coordinates are source-room Blender XY metres, like Furnishing.pivot.
export type LifeSurfaceKind = "shelf" | "counter" | "sink" | "stove" | "table" | "desk" | "bunk" | "locker";
export type LifeSurface = {
  id: string;
  room: number;
  kind: LifeSurfaceKind;
  /** Free-standing furniture code (decor) that carries this surface, if any. */
  furniture?: number;
  /** Slot positions on the surface: [x, y, top height]. Index = LifeItem slot. */
  slots: [number, number, number][];
  /** Where a person stands to use the surface. */
  approach: [number, number];
  /** Seat ids (life seats) that face this surface. */
  seats: string[];
};
export type LifeItemKind = "mug" | "plate" | "bowl" | "kettle" | "book" | "tablet" | "blanket" | "toolkit" | "flask";
export type LifeItemState = "clean" | "full" | "dirty" | "in-use";
export type LifeItem = {
  id: string;
  kind: LifeItemKind;
  /** Surface the item is returned to when tidied. */
  home: string;
  /** Personal items belong to one member; shared items have none. */
  owner?: string;
  state: LifeItemState;
  at: { surface: string; slot: number } | { person: string };
};
export type LifeTraits = {
  patience: 1 | 2 | 3 | 4 | 5;
  tidiness: 1 | 2 | 3 | 4 | 5;
  sociability: 1 | 2 | 3 | 4 | 5;
  chronotype: "early" | "even" | "late";
  drink: "tea" | "cocoa" | "water";
  habits: string[];
};
export type LifeNeeds = { energy: number; nourishment: number; social: number; comfort: number };
export type LifeActivityKind =
  | "sleep" | "eat" | "drink" | "wash" | "tidy" | "read" | "chat" | "rest" | "walk"
  | "work" | "rearrange" | "wait" | "hold" | "help" | "evacuate";
export type LifeStep = {
  kind: "go" | "pick" | "fill" | "use" | "put" | "wash" | "wait" | "move-furniture" | "give";
  room: number;
  surface?: string;
  seat?: string;
  item?: string;
  /** Person this step is for: the friend being helped, or who receives the item in a "give" step. */
  with?: string;
  since: number;
  until: number;
};
/** Pairwise relation as seen by one person; affinity −100…100, grown by talk, shared meals and help. */
export type LifeRelation = { with: string; affinity: number; helped: number };
export type LifePerson = {
  id: string;
  name: string;
  traits: LifeTraits;
  needs: LifeNeeds;
  room: number;
  holding?: string;
  activity: LifeActivityKind;
  /** Message key of the reason, localized by the client. */
  motive: string;
  step?: LifeStep;
  /** Strongest relations first, at most 5. */
  relations?: LifeRelation[];
};
export type LifeEvent = {
  at: number;
  who: string;
  /** Message key, e.g. "mug.washed". Params are ids or numbers, never free text. */
  key: string;
  params?: Record<string, string | number>;
  room?: number;
  item?: string;
};
export type CrewInitiative = {
  id: string;
  by: string;
  code: number;
  reason: "route" | "social";
  from: FurniturePlacement | null;
  to: FurniturePlacement;
  /** Expected walking saved per ship day, metres (route) or seats gained (social). */
  gain: number;
  at: number;
  state: "done" | "reverted";
};
export type LifeGoods = { tea: number; cocoa: number; rations: number; reserve: number; order: number };
export type LifeSnapshot = {
  revision: number;
  seconds: number;
  paused: boolean;
  initiative: boolean;
  people: LifePerson[];
  items: LifeItem[];
  surfaces: LifeSurface[];
  goods: LifeGoods;
  social?: { surface: string; room: number };
  /** Evacuation in force (app_core::alarm): people leave `rooms` for `safe`. */
  alarm?: { id: number; rooms: number[]; safe?: number; reason: string; by: string };
  events: LifeEvent[];
  initiatives: CrewInitiative[];
};
export type LifeProps = Partial<Feature> & {
  life?: LifeSnapshot;
  directory?: Directory;
  owner?: boolean;
  paused?: boolean;
  /** The member whose character block is shown alone (crew card). */
  memberId?: string;
  onChange?: (next: LifeSnapshot) => void;
};
export type FurnitureLayout = { rooms: number[]; items: FurniturePlacement[] };
export type SoundProps = Partial<Feature> & { paused?: boolean };

// The host supplies a public directory. No credential payload belongs in these contracts.
export type Member = {
  id: string;
  name: string;
  role: string;
  kind: "human" | "agent";
  subscriptionId?: string;
  machineId?: string;
  department?: string;
  managerId?: string;
  skillsetVersion?: number;
  model?: string;
  effort?: "auto" | "low" | "medium" | "high" | "xhigh";
  prompt?: string;
  customSkills?: { id: string; label: string; instruction: string }[];
  skills?: string[];
  photo?: string;
  avatar?: number;
  /** F76: excluded by the owner on the server; the member keeps its data and history but is no longer aboard. */
  excluded?: { at: number; by: string };
};
export type ProviderName =
  | "Claude" | "Codex" | "Kimi" | "GLM" | "Antigravity" | "API" | "Local model"
  | "ChatGPT" | "OpenAI API";
// Small, closed JSON results for local runtimes supporting structured output.
export type ReplySchema =
  | { type: "string"; minLength: number; maxLength: number }
  | { type: "array"; items: ReplySchema; minItems: number; maxItems: number }
  | { type: "object"; properties: Record<string, ReplySchema>; required: string[]; additionalProperties: false };
export type ModelOption = {
  id: string;
  name: string;
  efforts: readonly Exclude<NonNullable<Member["effort"]>, "auto">[];
  default?: boolean;
};
export type UsageLimits = { window?: number; week?: number; windowReset?: string; weekReset?: string };
export type Connection = {
  profileId?: string;
  id: string;
  name: string;
  provider: string;
  ownerId: string;
  machineId?: string;
  enabled: boolean;
  /** Live usage percentages. Each window has its own optional reset time. */
  limits?: UsageLimits & { groups?: (UsageLimits & { name: string })[] };
};
export type Machine = { id: string; name: string; platform: string; online: boolean; ownerId?: string };
export type MachinesProps = Partial<Feature> & {
  local?: Machine;
  publication?: import("react").ReactNode;
  onChange?: (remotes: Machine[]) => void;
};
export type Directory = { members: Member[]; subscriptions: Connection[]; machines: Machine[] };
export type CrewPanelProps = Partial<Feature> & {
  loadModels?: (account: Connection, signal: AbortSignal) => Promise<readonly ModelOption[]>;
  machinePanel?: import("react").ReactNode;
  phonePanel?: import("react").ReactNode;
  /** Crew life panel (worlds/ship/routines) shown under its own Crew tab. */
  lifePanel?: import("react").ReactNode;
  /** F55: department management panel shown under its own Crew tab. */
  departmentsPanel?: import("react").ReactNode;
  /** F55: extra department names supplied by the host for member assignment lists. */
  extraDepartments?: readonly string[];
  onMeeting?: (ids?: readonly string[]) => void;
  memberTools?: (member: Member) => import("react").ReactNode;
  /** Shipboard character of any saved member (worlds/ship/routines), shown in their card. */
  memberLife?: (member: Member) => import("react").ReactNode;
  directory?: Directory;
  onChange?: (next: Directory) => void;
  startAdding?: boolean;
  initialMemberId?: string;
  onInvite?: () => void;
  onLive?: (provider: string, data: Directory, account: Connection, targetMemberId?: string) => void;
  canLink?: boolean;
  profiles?: Record<
    string,
    {
      image?: string;
      position?: string;
      department?: string;
      room?: string;
      task?: string;
      status?: string;
    }
  >;
  onTalk?: (id: string) => void;
  paused?: boolean;
  /** F76: open the same live terminal the personal chat opens for this member (host decides the session). */
  onTerminal?: (id: string) => void;
  /** F76: ask the host to exclude this member; the host confirms once and the server decides. Given only to the owner. */
  onExclude?: (id: string) => void;
};
export type WorkItem = {
  id: string;
  goalId?: string;
  output?: { text: string; agentId: string; at: number };
  title: string;
  detail: string;
  ownerIds: string[];
  status: "done" | "active" | "blocked" | "pending" | "cancelled" | "handed-off";
  /** F76: the assignee was excluded; the task waits for the orchestrator to reassign it, progress kept. */
  handoff?: { from: string; to: string; at: number; letter: string };
  /** Optional inclusive calendar deadline, YYYY-MM-DD. No time zone conversion. */
  dueOn?: string;
  priority?: "normal" | "high";
  reason?: string;
  action?: { id: string; label: string };
};
export type Subgoal = { id: string; title: string; reason: string };
export type AssignmentsProps = Partial<Feature> & {
  subgoals?: readonly Subgoal[];
  onGoal?: (selected?: Subgoal) => void;
  onRun?: (taskId: string, agentId: string) => Promise<void>;
  onMeeting?: (task: WorkItem) => void;
  onSendToPhone?: (task: WorkItem) => void;
  runningTask?: string;
  onTalk?: (id: string) => void;
  directory?: Directory;
  items?: readonly WorkItem[];
  goal?: string;
  guided?: boolean;
  paused?: boolean;
  onChange?: (items: WorkItem[]) => void;
  onAction?: (action: string, item: WorkItem) => void;
};

export type Identity = { id: string; name: string; email: string; owner: boolean };
export type Session = {
  user: Identity | null;
  setup: boolean;
  external: boolean;
  members: Identity[];
  mailReady?: boolean;
  instance?: string;
  machineName?: string;
};
export type MembershipProps = Partial<Feature> & {
  session?: Session;
  token?: string;
  onSession?: (session: Session) => void;
  mode?: "login" | "invite";
  publicUrl?: string;
  externalLink?: import("react").ReactNode;
  onBack?: () => void;
};
export type Brief = {
  title: string;
  result: string;
  subgoals?: Subgoal[];
  roles: { id: string; role: string; skills: string[]; subscriptionId?: string }[];
  tasks: WorkItem[];
};
export type ProviderLinkProps = {
  endpoint?: string;
  provider: ProviderName;
  name: string;
  onConnected: (profileId: string) => void;
  onCancel: () => void;
  embedded?: boolean;
};

/**
 * F66: wire contract of the native terminal mirror (the providers slice's `session` call, relayed per machine). The server owns the CLI's tmux session; the client only views it.
 */
export type TerminalLaneState =
  /** The CLI's native TUI is starting in its lane. */
  | "starting"
  /** The same session that does the work is on screen. */
  | "live"
  /** No lane for this member and profile yet (no work started); nothing is asked of the model. */
  | "no-lane"
  /** Another viewer holds the lane; `takeover` replaces it. */
  | "busy-elsewhere"
  | "paused"
  /** Profile changed or removed, re-login, member stopped: frames are no longer served. */
  | "revoked"
  /** The lane ended (idle reap, stop); the work is not running. */
  | "stopped"
  /** The CLI is not installed or not signed in on that machine. */
  | "unavailable";
export type TerminalLaneKind = "plan" | "claude" | "kimi" | "antigravity" | "api" | "glm" | "custom_api" | "local_model";
export type TerminalMirror = {
  state: TerminalLaneState;
  profileId: string;
  agentId: string;
  kind: TerminalLaneKind;
  machineId?: string;
  /** Model and effort the lane actually runs with (never changed by viewing). */
  model?: string;
  effort?: string;
  /** Exact size of the tmux window being shown. */
  cols: number;
  rows: number;
  /** Lines of the same console's history included in the first frame. */
  historyLines?: number;
  /** A turn is running in the lane right now. */
  busy: boolean;
  /** Always false in F66: viewing is read-only. */
  write: false;
  /** Viewer connection id and frame cursor for long-polling. */
  connection?: string;
  cursor?: number;
  /** Raw terminal bytes (ANSI, UTF-8) since `cursor`; the first frame starts with a full redraw. */
  data?: string;
};
