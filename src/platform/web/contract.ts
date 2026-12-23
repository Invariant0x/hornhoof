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

/** Voice replies in the small bridge chat. The host hands over ready components and the chat only places them, so
    the bridge never imports the slice that records or plays. */
export type BridgeVoice = Readonly<{
  /** Its button takes the send arrow's place: hold to record and release to send, left cancels, up locks. Its parts
      are items of the chat's field row, which must be positioned and wrap: a bar covers the field, a refusal takes a
      line above it. `onSend` rejects when the reply was refused: the recording stays. */
  Record: import("react").ComponentType<{
    onSend: (file: File) => Promise<void>;
    disabled?: boolean;
    /** True while there is something to lose (the microphone is asked for or records, or a recording is not sent
        yet): the chat must not take `Record` away then. False again when it is sent or thrown away, or it goes. */
    onHold?: (held: boolean) => void;
  }>;
  /** One of the reader's own lines: its text, and a player for each recording its letter carries. */
  Body: import("react").ComponentType<{ body: string; agentId: string }>;
}>;
/** Sends a recording to this agent as one reply, with the dialog so far as history. `body` is what the letter carried
    (shown in the log), `answer` the reply. A refusal with `saved: true` carries that `body` when the host knows it. */
export type BridgeVoiceSend = (
  agentId: string,
  file: File,
  history: ReadonlyArray<{ who: "me" | "mira"; body: string }>,
  told?: (receipt: Receipt) => void,
) => Promise<{ body: string; answer: string }>;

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

// Crew life (directions/ship/routines). Times are life seconds: real unpaused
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
  /** The server advances this boundary on a personal memory reset. */
  memoryResetAt?: number;
  id: string;
  name: string;
  role: string;
  kind: "human" | "agent";
  subscriptionId?: string;
  /** F45: the subscription the agent goes back to from a reserve (`Connection.reserveId`). Only the server writes it. */
  homeSubscriptionId?: string;
  /** F45: the owner's model and effort from before the reserve. Server-written, restored with the return. */
  homeModel?: string;
  homeEffort?: Member["effort"];
  machineId?: string;
  department?: string;
  managerId?: string;
  skillsetVersion?: number;
  /** F06: skillsetVersion before the profiles migration (0 = none); kept only to undo it. */
  skillsetFrom?: number;
  model?: string;
  effort?: "auto" | "low" | "medium" | "high" | "xhigh";
  prompt?: string;
  customSkills?: { id: string; label: string; instruction: string }[];
  skills?: string[];
  /** F06/F04: the broad profiles the agent holds (crew/contract/profile-catalog.json); the first officer's is implied. */
  profiles?: string[];
  photo?: string;
  avatar?: number;
  /** F76: excluded by the owner on the server; the member keeps its data and history but is no longer aboard. */
  excluded?: { at: number; by: string };
};
export type ProviderName =
  | "Claude" | "Codex" | "Kimi" | "GLM" | "Antigravity" | "API" | "Local model"
  | "ChatGPT" | "OpenAI API" | "Codex API";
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
/** "gateway" identifies only the model confirmed by the completed responses of the current turn.
 * It cannot confirm reasoning effort. The last three values are from older servers. */
export type FactSource = "cli" | "cli-cached" | "gateway" | "setting" | "protocol" | "journal" | "status-line";
export type RuntimeFacts = {
  model?: string;
  effort?: string;
  modelSource?: FactSource;
  effortSource?: FactSource;
  via?: "protocol" | "journal" | "status-line";
  confirmedAt?: number;
};
// F45: `windowMinutes` and `weekMinutes` are the lengths of the windows the provider actually sent (optional and
// backward compatible: without them the windows are the 5 hours and the 7 days).
export type UsageLimits = {
  window?: number;
  week?: number;
  windowReset?: string;
  weekReset?: string;
  windowMinutes?: number;
  weekMinutes?: number;
  /** Of a whole subscription: the percent the server holds the threshold against; drawn windows may show less. */
  used?: number;
};
export type Connection = {
  profileId?: string;
  id: string;
  name: string;
  provider: string;
  ownerId: string;
  machineId?: string;
  enabled: boolean;
  /**
   * F45: where this project stops using the subscription, in whole percent (1 to 100) of the subscription's own usage,
   * whoever used it. Reached in any window, its agents pause. Absent: 100.
   */
  cap?: number;
  /** F45: another subscription of this computer that the agents move to while this one is at its `cap`. */
  reserveId?: string;
  /** F100: records of one owner and provider that carry the same group are one subscription, one per computer. */
  group?: string;
  /** Live usage percentages. Each window has its own optional reset time. */
  limits?: UsageLimits & { groups?: (UsageLimits & { name: string })[] };
  /** The request for `limits`: still on its way, failed, or refused because the sign-in ended. Absent: answered, or nothing to ask. Never saved. */
  /** `waiting`: signed in, but the token cannot read usage; figures come with an agent's first answer. */
  limitsState?: "loading" | "error" | "signed-out" | "waiting";
};
/** F94: the CLIs of a server (`providers/contract/clients.json`). */
export type ClientName = "claude" | "codex" | "kimi" | "opencode" | "antigravity";
export type ClientVersion = {
  client: ClientName;
  /** The version a new line starts with. */
  inUse: string | null;
  available: string | null;
  state: "current" | "available" | "downloading" | "failed" | "unsupported";
  /** A `client_update_*` code with `failed`. */
  error: string | null;
};
/** The agent's running CLI line: the version it was started with. */
export type ClientLine = { client: ClientName; version: string; busy: boolean };
export type ClientUpdates = {
  clients: readonly ClientVersion[];
  /** `null`: the agent has no line running. */
  line: ClientLine | null;
  /** What became of the owner's press. */
  pressed?: { client: ClientName; phase: "downloading" | "after_turn" | "failed" };
  /** Grows when the agent's line has to be opened anew on the new version. */
  restarts: number;
  update: (client: ClientName) => void;
};
/** The computer, the Docker engine and this project's share of that engine. Memory is in bytes. */
export type MachineResources = {
  dockerCpus: number;
  dockerMemory: number;
  cpuPercent: number;
  ramPercent: number;
  hostCpus?: number;
  hostMemory?: number;
  processor?: string;
};
export type Machine = { id: string; name: string; platform: string; online: boolean; ownerId?: string };
export type MachinesProps = Partial<Feature> & {
  /** @deprecated Ignored. External access lives in project settings. */
  publication?: import("react").ReactNode;
  local?: Machine;
  onChange?: (remotes: Machine[]) => void;
};
export type HireRequest = {
  id: string;
  person: Member;
  profileId: string;
  /** The server could take no model from the officer's answer; it does not ask again. */
  unfit?: true;
};
export type Directory = {
  /** When enabled, the crew's character influences professional choices as well as tone. */
  characterDecisions?: boolean;
  /** Not roster members until the coordinator returns a validated configuration. */
  hiring?: HireRequest[];
  members: Member[];
  /** The first officer's member id, `null` for nobody. Only the server writes it (shared/crew). */
  firstOfficer?: string | null;
  subscriptions: Connection[];
  machines: Machine[];
  /** F95: skill ids of the standing duties the captain said this project does not need (shared/crew). */
  declinedDuties?: string[];
  /** The owner's interface language: the server writes its letters about the crew in it. */
  locale?: "en" | "ru" | "pt-BR";
};
/** Tokens a subscription's turns used; `null`: its program does not tell that number. Cache is read and written. */
export type TokenSum = { input: number | null; output: number | null; cacheRead: number | null; cacheWrite: number | null };
/** `available: false`: nothing counts them. `week` is 7 days and `month` 30, both with today. */
export type TokenPeriods =
  | { available: false }
  | { available: true; today: TokenSum; week: TokenSum; month: TokenSum; all: TokenSum; counting?: boolean };
export type CrewPanelProps = Partial<Feature> & {
  /** @deprecated Ignored by the roster. */
  onMeeting?: (ids?: readonly string[]) => void;
  /** @deprecated Ignored by the roster. */
  onTalk?: (id: string) => void;
  /** @deprecated Ignored. There are no per-subscription permission controls. */
  subscriptionTools?: (account: Connection, agents: readonly Member[]) => import("react").ReactNode;
  loadModels?: (account: Connection, signal: AbortSignal) => Promise<readonly ModelOption[]>;
  /** Provider-specific label for a usage window. The roster has its own fallback. */
  periodLabel?: (minutes: number, language: "en" | "ru" | "pt-BR") => string;
  loadTokens?: (account: Connection, signal: AbortSignal) => Promise<TokenPeriods | undefined>;
  loadRuntime?: (account: Connection, agentId: string, signal: AbortSignal) => Promise<RuntimeFacts>; // F46: read only
  machineResources?: Readonly<Record<string, MachineResources>>;
  onlinePhones?: number;
  devicesLoading?: boolean;
  machinePanel?: import("react").ReactNode;
  machineDetail?: (id: string) => import("react").ReactNode;
  phonePanel?: import("react").ReactNode;
  /** @deprecated Retained for older hosts. The work panel never mounts a ship view. */
  lifePanel?: import("react").ReactNode;
  /** F55: extra department names supplied by the host for member assignment lists. */
  extraDepartments?: readonly string[];
  /** F95: a repository is connected to the project, so it is one of software development. */
  repositoryConnected?: boolean;
  memberTools?: (member: Member) => import("react").ReactNode;
  /** The agent’s optional personality view. Human accounts have no shipboard character. */
  memberLife?: (member: Member) => import("react").ReactNode;
  directory?: Directory;
  onChange?: (next: Directory) => void;
  startAdding?: boolean;
  /** The member whose card is open; the panel follows a change of it (address, back and forward). */
  initialMemberId?: string;
  /** P3: the panel opened a member's card (`id`) or closed it (`undefined`), so the host can keep the address. */
  onOpenMember?: (id: string | undefined) => void;
  /** U1-2: the subtab the host opens the panel on and the panel follows (#/crew, #/crew/subscriptions, #/crew/devices);
   * `startAdding` opens Subscriptions and `initialMemberId` opens Team whatever it says. */
  tab?: "members" | "subscriptions" | "machines";
  /** U1-2: the user switched the subtab (the host updates its address). */
  onTab?: (tab: "members" | "subscriptions" | "machines") => void;
  onInvite?: () => void;
  onLive?: (provider: string, data: Directory, account: Connection, targetMemberId?: string) => void;
  canLink?: boolean;
  /** F45: the service no longer accepts a subscription's sign-in; opens the sign-in form for its profile. */
  onSignIn?: (account: Connection) => void;
  /** F100: takes the sign-in of a subscription's record off its computer; refused while a turn of it runs. */
  onDeleteSignIn?: (account: Connection) => Promise<unknown>;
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
  paused?: boolean;
  /** F76: open the same live terminal the personal chat opens for this member (host decides the session). */
  onTerminal?: (id: string) => void;
  /** F46: the live terminal is open over the panel; when it closes the open card reads its agent's facts again. */
  terminalOpen?: boolean;
  /** F76: ask the host to exclude this member; the host confirms once and the server decides. Given only to the owner. */
  onExclude?: (id: string) => void;
};
export type TaskContribution = {
  memberId: string;
  /** Positive integer share weight summing to 100 across confirmed contributions. */
  share: number;
};
/** F91: the independent review of a development task (one with a `repository`), bound to one version of
 * its result. The server writes the time and the models and annuls it on a new result or a changed model. */
export type TaskReviewStatus = "assigned" | "reviewing" | "changes" | "approved";
export type TaskReviewVersion = { resultHash: string; at: number; commit?: string };
/** A review refused before the model call. Previous clients can ignore this additional field. */
export type ReviewRefusalReason =
  | "no_access" | "no_packet" | "sensitive_files"
  | "submodule_changes" | "binary_files" | "non_text" | "too_large"
  | "copies_unavailable" | "packet_facts_unavailable" | "not_on_machine";
export type TaskReview = {
  reviewerId: string;
  status: TaskReviewStatus;
  version?: TaskReviewVersion;
  notes?: string;
  /** Server-recorded: the commit whose packet the reviewer's turn was given. */
  packet?: { commit: string };
  /** Why a reviewer's turn ended without a verdict; only with `assigned`. */
  code?: "reviewer_offline" | "limit" | "paused";
  /** Only on an assigned review that could not start, mutually exclusive with code. */
  refusal?: ReviewRefusalReason;
  /** Server-recorded actual models of author and reviewer at the verdict. */
  models?: { author: { provider: string; model: string }; reviewer: { provider: string; model: string } };
  /** Server-stamped unix ms. */
  at?: number;
};
export type TaskAcceptance = {
  /** Stable server-stamped acceptance ID (`acc:{scope_len}:{scope}:{task_id}`). */
  id: string;
  /** Server-stamped owner principal ID who confirmed acceptance. */
  acceptedBy: string;
  /** Server-stamped unix ms timestamp of acceptance. */
  acceptedAt: number;
  /** Server-computed SHA-256 hex digest of normalized accepted output text. */
  resultHash: string;
  /** Author agent ID of the confirmed output. */
  outputAgentId: string;
  /** Server timestamp of the confirmed output. */
  outputAt: number;
  /** Agreed integer difficulty 1..=10 frozen at acceptance time, if set. */
  difficulty?: number;
  /** Subgoal ID frozen at acceptance time, if linked. */
  goalId?: string;
  /** Confirmed participant contribution shares summing to 100, frozen at acceptance time. */
  contributions: TaskContribution[];
  /** F91: the review the server took for a development task: reviewer, version and models. */
  review?: { reviewerId: string; version: TaskReviewVersion; models?: TaskReview["models"] };
  /** F91: the owner accepted a development task by hand without a valid review. A record of that
   * decision only: it is never a passed review and never lets the work be integrated. On a request the
   * client sends `{ reason }`; the server adds why the review did not count. */
  acceptedWithoutReview?: { reason: string; review?: "none" | "not_approved" | "stale" };
};
/** The work turn's delivery report. Independent review and integration use the server's actual commit. */
export type HandIn = {
  outcome: "taken" | "unchanged" | "refused";
  reason?: string;
  commit?: string;
};
export type WorkItem = {
  id: string;
  goalId?: string;
  output?: { text: string; agentId: string; at: number };
  /** Only for the current result of a development task. Absent for existing tasks and ordinary messages. */
  handIn?: HandIn;
  title: string;
  detail: string;
  ownerIds: string[];
  status: "done" | "active" | "blocked" | "pending" | "cancelled" | "handed-off";
  /** F91: when the task was last handed out (became `active`). Written by the server only; a value a
   * client sends is ignored. Absent on older tasks. */
  readonly turnAt?: number;
  /** F76: the assignee was excluded; the task waits for the orchestrator to reassign it, progress kept. */
  handoff?: { from: string; to: string; at: number; letter: string };
  /** Optional inclusive calendar deadline, YYYY-MM-DD. No time zone conversion. */
  dueOn?: string;
  priority?: "normal" | "high";
  /** Agreed integer difficulty 1..=10. */
  difficulty?: number;
  /** Optional agreed readiness criterion (plain text, max 2000 chars). */
  acceptanceCriteria?: string;
  /** Server-verified immutable acceptance record. */
  acceptance?: TaskAcceptance;
  /** The repository of its department the task works in (a development task, F55/F91). */
  repository?: { departmentId: string; repositoryId: string };
  /** A task with code: it gets its own copy of the ship's repository. A named `repository` means the same. */
  code?: boolean;
  /** F91: the independent review of a development task. */
  review?: TaskReview;
  /** What the one who decides said about the approved commit; the server holds it for that commit only. */
  decision?: { value: "merge" | "keep" | "return"; by?: string; head?: string; notes?: string };
  reason?: string;
  action?: { id: string; label: string };
};
export type Subgoal = { id: string; title: string; reason: string };
/** The task form only needs names and references to repositories the user can select. */
export type TaskDepartment = {
  id: string;
  name: string;
  repositories?: readonly { id: string; name: string; branch: string }[];
};
export type TaskDepartments = (signal?: AbortSignal) => Promise<{ departments: readonly TaskDepartment[] }>;
export type AssignmentsProps = Partial<Feature> & {
  loadDepartments?: TaskDepartments;
  /** Owner tools for this saved repository task. A locked task allows inspection only. */
  copyTools?: (task: WorkItem, locked: boolean) => import("react").ReactNode;
  /** Retry delivery of the existing work without sending a second prompt. */
  retryHandIn?: (task: WorkItem) => Promise<HandIn>;
  subgoals?: readonly Subgoal[];
  onGoal?: (selected?: Subgoal) => void;
  onRun?: (taskId: string, agentId: string) => Promise<void>;
  /** Gives an ordinary task's result back to the agent with the owner's remark. */
  onReturn?: (taskId: string, agentId: string, remark: string) => Promise<void>;
  onMeeting?: (task: WorkItem) => void;
  onSendToPhone?: (task: WorkItem) => void;
  onTalk?: (id: string) => void;
  directory?: Directory;
  items?: readonly WorkItem[];
  goal?: string;
  guided?: boolean;
  paused?: boolean;
  /** Whether the active principal owns the project; acceptance controls fail closed unless explicitly true. */
  owner?: boolean;
  onChange?: (items: WorkItem[]) => void;
  /** A project may acknowledge saves. On refusal the task form retains its draft. */
  onSave?: (items: WorkItem[]) => Promise<boolean>;
  onAction?: (action: string, item: WorkItem) => void;
  /** The explanation of a review refusal in the board's language, if known to the provider. */
  reviewRefusalPhrase?: (reason: string, language: "en" | "ru" | "pt-BR") => string | null | undefined;
};

export type Identity = { id: string; name: string; email: string; owner: boolean; excluded?: { at: number; by: string } }; // excluded: removed from the team by the owner (membership)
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
/** F54→F55: a department the first officer proposed inside the plan. The captain's one approval of the plan covers it. */
export type PlanDepartment = {
  /** 1..80 characters; a repeat is told by the folded name. */
  name: string;
  /** Up to 400 characters. */
  purpose: string;
  /** An agent of the crew or a `roles[].id` of this plan; never the captain or a person. */
  leadId?: string;
  /** Ids of `tasks` of this plan; one task belongs to at most one department. The tasks stay on the F07 board. */
  taskIds: string[];
};
/** One task the approval of a plan starts: the task and the agent that works on it. */
export type PlanLaunch = { taskId: string; agentId: string };
export type Brief = {
  title: string;
  result: string;
  subgoals?: Subgoal[];
  roles: { id: string; role: string; skills: string[]; subscriptionId?: string }[];
  tasks: WorkItem[];
  /** F06 P4: the catalog profiles the plan chose for a new role, keyed by its role id (`roles` keeps its locked shape). */
  roleProfiles?: Record<string, string[]>;
  /** F95: the recommended duties the captain unchecked in the approved plan. */
  declinedDuties?: string[];
  /** F54→F55: departments of the plan. Absent means none; a plan without them is accepted and started as before. */
  departments?: PlanDepartment[];
};
export type ProviderLinkProps = {
  endpoint?: string;
  provider: ProviderName;
  name: string;
  /** F45: sign in again into exactly this profile: no other profile can be chosen, created or removed. */
  profileId?: string;
  onConnected: (profileId: string) => void;
  onCancel: () => void;
  /** One's own API was given an http address: the parent goes on with "Local model" as the provider. */
  onLocalModel: () => void;
  embedded?: boolean;
  /** The other computer the sign-in runs on, by name; absent for this one. */
  computer?: string;
};

/**
 * F66: wire contract of the native terminal mirror (the providers slice's `session` call, relayed per machine). The server owns the agent's tmux session and grants input only to its local owner.
 */
export type TerminalLaneState =
  /** The CLI's native TUI is starting in its lane. */
  | "starting"
  /** The CLI waits for a decision only its owner may make (e.g. terms of use); the owner answers on the screen. */
  | "owner-action"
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
  /** True only for the local owner with authority: the console takes keys (`input`). Everyone else views. */
  write: boolean;
  /** Viewer connection id and frame cursor for long-polling. */
  connection?: string;
  cursor?: number;
  /** Raw terminal bytes (ANSI, UTF-8) since `cursor`; the first frame starts with a full redraw. */
  data?: string;
};

/**
 * A line of a department group as inbox gives it and the chat draws it (groups contract §2). Who wrote it comes
 * from the server; `via` marks a line that came from a linked messenger; `id` is the server's line id.
 */
/** What is known to have become of your own letter: it reached the agent's box, or the agent read it. Only the host
    says it, from a fact it has; a chat never infers it, and a line without one is shown without a mark.
    A send callback may be given `told` as its last argument to say it for the line it was called for; "read" never
    goes back to "delivered". A refusal with `saved: true` means the letter is in the box although the call failed:
    the chat keeps the line and gives nothing back to the composer, so nothing is sent twice. */
export type Receipt = "delivered" | "read" | "deferred";
export type GroupMessage = ({ who: "me" } | { who: "agent"; agentId: string } | { who: "person"; personId: string; name: string }) & {
  body: string;
  via?: "telegram" | "slack";
  id?: string;
  receipt?: Receipt;
};
export type GroupMessages = Array<GroupMessage>;
