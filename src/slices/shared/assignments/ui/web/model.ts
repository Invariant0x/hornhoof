import type { AssignmentsProps, Directory, Member, TaskContribution, WorkItem } from "@contract";
import type { Language } from "#locale";
import { fold, sameSubscription } from "../../../crew/ui/web";
import { copy } from "./copy";
import {
  acceptItem as buildAccepted,
  canAcceptTask,
  eligibleContributors,
  equalContributions,
  isCriteriaText,
  isDifficulty,
  MAX_CRITERIA_CHARS,
  MAX_DIFFICULTY,
  MIN_DIFFICULTY,
  validateContributions,
  validateDraftMeta,
} from "./acceptance";

export {
  canAcceptTask,
  eligibleContributors,
  equalContributions,
  isCriteriaText,
  isDifficulty,
  MAX_CRITERIA_CHARS,
  MAX_DIFFICULTY,
  MIN_DIFFICULTY,
  validateContributions,
};

export const states = copy.en.states;
export type Status = WorkItem["status"];
export const statuses = Object.keys(states) as Status[];
export const columns: Status[] = ["pending", "active", "blocked", "done"];
// Shown only while the orchestrator still has handed-off tasks to reassign.
export const handedOff: Status = "handed-off";
export type Filters = { query: string; status: Status | ""; owner: string; subscription: string };
export const clean: Filters = { query: "", status: "", owner: "", subscription: "" };
export const unassigned = ":none";
export const nameOf = (m?: Member, language: Language = "en") => m?.name || copy[language].unassigned;
export const numberOf = (n: number) => "#" + String(n + 1).padStart(2, "0");

const DUE_ON_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
const MONTH_DAYS = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] as const;

export function isDueOn(value: unknown): value is string {
  if (typeof value !== "string") return false;
  const match = DUE_ON_RE.exec(value);
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (year < 1 || year > 9999 || month < 1 || month > 12) return false;
  const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
  const maxDay = month === 2 && leap ? 29 : MONTH_DAYS[month - 1]!;
  return day >= 1 && day <= maxDay;
}

export function localToday(now: Date = new Date()): string {
  const year = String(now.getFullYear()).padStart(4, "0");
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

export function msUntilLocalMidnight(now: Date = new Date()): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 0, 0);
  return Math.max(1, next.getTime() - now.getTime());
}

export function watchLocalDay(onChange: (today: string) => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last = localToday();
  const schedule = () => {
    timer = setTimeout(sync, msUntilLocalMidnight());
  };
  const sync = () => {
    const current = localToday();
    if (current !== last) {
      last = current;
      onChange(current);
    }
    schedule();
  };
  const onVisible = () => {
    if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
    if (timer !== undefined) clearTimeout(timer);
    sync();
  };
  schedule();
  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", onVisible);
  }
  return () => {
    if (timer !== undefined) clearTimeout(timer);
    if (typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", onVisible);
    }
  };
}

export type DueState = "overdue" | "today" | "scheduled";

export function dueState(
  item: Pick<WorkItem, "dueOn" | "status">,
  today: string = localToday(),
): DueState | null {
  if (!isDueOn(item.dueOn)) return null;
  if (item.status === "done" || item.status === "cancelled") return "scheduled";
  if (item.dueOn < today) return "overdue";
  if (item.dueOn === today) return "today";
  return "scheduled";
}

export function formatDueOn(
  dueOn: string,
  language: Language = "en",
  today: string = localToday(),
  includeYear = false,
): string {
  if (!isDueOn(dueOn)) return dueOn;
  const year = Number(dueOn.slice(0, 4));
  const month = Number(dueOn.slice(5, 7));
  const day = Number(dueOn.slice(8, 10));
  const sameYear = !includeYear && isDueOn(today) && dueOn.slice(0, 4) === today.slice(0, 4);
  const date = new Date(Date.UTC(2000, month - 1, day, 12, 0, 0));
  date.setUTCFullYear(year, month - 1, day);
  return new Intl.DateTimeFormat(language, {
    day: "numeric",
    month: "short",
    ...(sameYear ? {} : { year: "numeric" }),
    timeZone: "UTC",
  }).format(date);
}

/** The done tasks of every sub-goal that have left the board. */
export const pastOf = (past: Readonly<Record<string, number>>) => Object.values(past).reduce((sum, n) => sum + n, 0);

export function progressOf(items: readonly Pick<WorkItem, "status">[], past = 0) {
  let done = past;
  let total = past;
  for (const item of items) {
    if (item.status === "cancelled") continue;
    total++;
    if (item.status === "done") done++;
  }
  return { done, total };
}

/** The captain cancels any saved task, others only pending or blocked work without a result; a cancelled one
 * only goes back to the queue. The server refuses the rest. */
export function allowedStatuses(original: Pick<WorkItem, "status" | "output"> | undefined, captain = true): Status[] {
  if (!original) return [...columns];
  const { status } = original;
  const free = captain || !original.output;
  if (status === "cancelled") return free ? ["cancelled", "pending"] : ["cancelled"];
  const cancel: Status[] = captain || (free && (status === "pending" || status === "blocked")) ? ["cancelled"] : [];
  return status === "handed-off" ? [handedOff, ...columns, ...cancel] : [...columns, ...cancel];
}

/** One subscription on several computers is one choice of the filter: its first record stands for it. */
export const firstOf = (all: Directory["subscriptions"], link: Directory["subscriptions"][number]) =>
  all.find((s) => sameSubscription(s, link))!;

/** Whether it is the agent who is to move on an open task: with a result and no remark it waits for review. */
export const agentsTurn = (t: WorkItem) => !t.output || !!t.remark;

/** `waiting`: the host's words for why an agent cannot be asked now, such as a threshold of its subscription; asked
 * with no agent for the one who accepts results. */
export function directoryIndex(directory: Directory, items: readonly WorkItem[], waiting?: (agentId?: string, owners?: readonly string[]) => string | undefined) {
  const people = new Map(directory.members.map((m) => [m.id, m]));
  const links = new Map(directory.subscriptions.map((s) => [s.id, s]));
  const devices = new Map(directory.machines.map((s) => [s.id, s]));
  const connection = (person?: Member) =>
    person?.subscriptionId ? links.get(person.subscriptionId) : undefined;
  const current = new Map<string, WorkItem[]>();
  items.forEach((t) => {
    if (t.status === "active")
      for (const id of new Set(t.ownerIds)) {
        if (!current.has(id)) current.set(id, []);
        current.get(id)!.push(t);
      }
  });
  const subscription = (person?: Member) => {
    const link = connection(person);
    return link && firstOf(directory.subscriptions, link).id;
  };
  /** Why a task that is still to be done, or its result to be accepted, waits for an agent that cannot be asked now. */
  const waits = (t: WorkItem) => {
    if (t.status !== "pending" && t.status !== "active") return undefined;
    if (!agentsTurn(t)) return waiting?.(undefined, t.ownerIds);
    const agent = t.ownerIds.find((id) => people.get(id)?.kind === "agent" && !people.get(id)?.excluded);
    return agent === undefined ? undefined : waiting?.(agent);
  };
  /** Hires on their way: on a task already, on no list of people yet. */
  const coming = new Map((directory.hiring ?? []).map((hire) => [hire.person.id, hire.person]));
  return { people, coming, links, devices, connection, subscription, current, waits };
}
export type Index = ReturnType<typeof directoryIndex>;

/** The chat a task is discussed in, one that is there already: with the agent who does it, else the group of the
 * department of whoever is on it. `groups` are the viewer's; those of departments carry their names. */
export function taskChat(
  item: Pick<WorkItem, "ownerIds">,
  { people, coming }: Pick<Index, "people" | "coming">,
  groups: NonNullable<AssignmentsProps["groups"]> = {},
) {
  const agent = item.ownerIds.find((id) => people.get(id)?.kind === "agent" && !people.get(id)?.excluded);
  if (agent !== undefined) return { kind: "direct" as const, id: agent };
  for (const owner of item.ownerIds) {
    const department = (people.get(owner) ?? coming.get(owner))?.department;
    if (!department) continue;
    // A group somebody made (`room-…`) may bear the same name.
    const id = Object.keys(groups).find((key) => !key.startsWith("room-") && fold(groups[key]!.name) === fold(department));
    if (id !== undefined) return { kind: "group" as const, id };
  }
  return undefined;
}
export type Row = { item: WorkItem; no: string; owners: Member[] };

// The subscription owns the provider profile and the installation that can run it.
// An agent's display preferences cannot turn an offline connection into a live one.
export function availableAgents(item: WorkItem, index: Index): Member[] {
  if (item.status !== "pending" && item.status !== "active") return [];
  return [...new Set(item.ownerIds)].flatMap((id) => {
    const person = index.people.get(id);
    if (person?.kind !== "agent") return [];
    const link = index.connection(person);
    if (!link?.enabled || !link.profileId?.trim() || !link.machineId) return [];
    return index.devices.get(link.machineId)?.online ? [person] : [];
  });
}

const norm = (value: string) =>
  value
    .trim()
    .toLowerCase()
    .replaceAll("ё", "е")
    .normalize("NFD")
    .replace(/([a-z])[\u0300-\u036f]+/g, "$1")
    .normalize("NFC");
/** F102: who answers for a task, always a person, by the server's own order: the one named, else the person
 * who does it, else whose agent does it, else the captain. */
export function responsible(item: Pick<WorkItem, "ownerIds" | "responsibleId">, index: Pick<Index, "people" | "connection">) {
  const person = (id?: string) => {
    const found = id ? index.people.get(id) : undefined;
    return found?.kind === "human" && !found.excluded ? found.id : undefined;
  };
  const doers = item.ownerIds.map((id) => index.people.get(id));
  return (
    person(item.responsibleId) ??
    item.ownerIds.map(person).find(Boolean) ??
    doers.map((doer) => person(index.connection(doer)?.ownerId)).find(Boolean) ??
    "captain"
  );
}

/** How many tasks still open the person answers for. */
export function openAnsweredBy(directory: Directory, items: readonly WorkItem[], person: string) {
  const index = directoryIndex(directory, items);
  return items.filter((t) => t.status !== "done" && t.status !== "cancelled" && responsible(t, index) === person).length;
}

export function visibleRows(
  items: readonly WorkItem[],
  index: Index,
  f: Filters,
  language: Language = "en",
  /** How many done tasks have left the board: the numbers of the rest go on from them. */
  past = 0,
): Row[] {
  const needle = norm(f.query),
    words = needle.split(/\s+/);
  const exact = /^#?\d+$/.test(needle) ? Number(needle.replace("#", "")) : null;
  return items
    .map((item, i) => ({
      item,
      no: numberOf(past + i),
      owners: item.ownerIds.flatMap((id) => index.people.get(id) ?? []),
    }))
    .filter(({ item, no, owners }) => {
      if (f.status && item.status !== f.status) return false;
      if (f.owner && (f.owner === unassigned ? owners.length > 0 : !item.ownerIds.includes(f.owner)))
        return false;
      if (f.subscription) {
        const assigned = owners.map(index.subscription).filter(Boolean);
        if (f.subscription === unassigned ? assigned.length > 0 : !assigned.includes(f.subscription))
          return false;
      }
      if (!needle || exact === Number(no.slice(1))) return true;
      const text = norm(
        [
          item.title,
          item.detail,
          item.acceptanceCriteria,
          item.reason,
          item.dueOn,
          item.id,
          copy[language].states[item.status],
          ...owners.flatMap((m) => [m.name, m.role, index.connection(m)?.name]),
        ].join(" "),
      );
      return words.every((w) => text.includes(w));
    })
    .sort(
      (a, b) =>
        Number(exact === Number(b.no.slice(1))) - Number(exact === Number(a.no.slice(1))) ||
        Number(b.item.priority === "high") - Number(a.item.priority === "high"),
    );
}

export class TaskError extends Error {
  constructor(
    readonly key:
      | "locked"
      | "missingTitle"
      | "missingReason"
      | "invalidDue"
      | "invalidStatus"
      | "statusChanged"
      | "invalidDifficulty"
      | "invalidCriteria"
      | "invalidShares",
  ) {
    super(copy.en[key]);
  }
}

const throwTaskError = (key: TaskError["key"]): never => {
  throw new TaskError(key);
};

export function replaceItem(
  items: readonly WorkItem[],
  draft: WorkItem,
  assignOnly: boolean,
) {
  const original = items.find((t) => t.id === draft.id);
  const ownerIds = [...new Set(draft.ownerIds.filter(Boolean))];
  if (!original && assignOnly) throw new TaskError("locked");
  if (original && assignOnly) {
    return items.map((t) => (t === original ? { ...t, ownerIds } : t));
  }
  const title = draft.title.trim();
  if (!title) throw new TaskError("missingTitle");
  const allowed = allowedStatuses(original);
  if (!allowed.includes(draft.status)) throw new TaskError("invalidStatus");
  // Where a task stands stays with it while its status does; a waiting one must say why.
  const stays = draft.status === "blocked" || draft.status === original?.status;
  const reason = stays ? draft.reason?.trim() || undefined : undefined;
  if (draft.status === "blocked" && !reason) throw new TaskError("missingReason");
  if (draft.dueOn !== undefined && draft.dueOn !== "" && !isDueOn(draft.dueOn)) throw new TaskError("invalidDue");
  const { difficulty, acceptanceCriteria } = validateDraftMeta(draft, throwTaskError);
  const dueOn = draft.dueOn || undefined;
  // A settings form may be older than a just-finished run. Only the host writes output & acceptance.
  const next: WorkItem = {
    ...draft,
    title,
    ownerIds,
    detail: draft.detail.trim(),
    reason,
    output: original?.output,
    acceptance: original?.acceptance,
  };
  if (dueOn) next.dueOn = dueOn;
  else delete next.dueOn;
  if (difficulty !== undefined) next.difficulty = difficulty;
  else delete next.difficulty;
  if (acceptanceCriteria) next.acceptanceCriteria = acceptanceCriteria;
  else delete next.acceptanceCriteria;
  return original ? items.map((t) => (t === original ? next : t)) : [...items, next];
}

export function acceptItem(
  items: readonly WorkItem[],
  original: WorkItem,
  contributions?: readonly TaskContribution[],
): WorkItem[] {
  return buildAccepted(items, original, contributions, throwTaskError);
}

export type Workload = { id: string; person?: Member; now: Row[]; next: Row[] };

// Tasks retain the priority order of the board. Completed work stays in the
// history. Joint work is visible to each participant, including co-owners.
export function workloads(rows: Row[], index: Index, filters: Filters): Workload[] {
  const groups = new Map<string, Workload>();
  for (const [id, person] of index.people) {
    if (filters.owner && filters.owner !== id) continue;
    if (filters.subscription && filters.subscription !== (index.subscription(person) ?? unassigned))
      continue;
    groups.set(id, { id, person, now: [], next: [] });
  }
  for (const row of rows) {
    const status = row.item.status;
    if (status === "done" || status === "cancelled") continue;
    if (
      !row.owners.length &&
      (!filters.owner || filters.owner === unassigned) &&
      !groups.has(unassigned)
    ) {
      groups.set(unassigned, { id: unassigned, now: [], next: [] });
    }
    for (const id of row.owners.length ? new Set(row.owners.map((m) => m.id)) : [unassigned]) {
      const group = groups.get(id);
      if (group) (status === "pending" ? group.next : group.now).push(row);
    }
  }
  const rank = (w: Workload) =>
    w.now.length ? (w.now[0]!.item.status === "active" ? 0 : 1) : w.next.length ? 2 : 3;
  const displayed = [...groups.values()].filter(
    (g) => g.now.length || g.next.length || (!filters.status && !filters.query.trim()),
  );
  for (const group of displayed)
    group.now.sort((a, b) => Number(b.item.status === "active") - Number(a.item.status === "active"));
  return displayed.sort((a, b) => rank(a) - rank(b));
}
