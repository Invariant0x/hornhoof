import { isMachine } from "./people";
import { displayName, displayProvider } from "./catalog";
import { availableConnections } from "./connectionFlow";
import { compatibleMember, dynamicModels } from "./profile";
import { skillIds, listSkills } from "./skills";
import type { Connection, Directory, Machine, Member } from "@contract";

export type Tab = "members" | "subscriptions" | "machines";
export type Item = Directory[Tab][number];

export function put<T extends { id: string }>(all: T[], next: T) {
  return all.some((item) => item.id === next.id)
    ? all.map((item) => (item.id === next.id ? next : item))
    : [...all, next];
}

export function connectionFor(directory: Directory, member: Member) {
  if (member.kind !== "agent") return;
  return directory.subscriptions.find((s) => s.id === member.subscriptionId);
}

export function machineFor(directory: Directory, member: Member) {
  const bound = connectionFor(directory, member)?.machineId;
  const id = bound === "local" && isMachine(member.machineId) ? member.machineId : bound ?? member.machineId;
  return directory.machines.find((m) => m.id === id);
}

/** F76: an excluded member keeps its data in the record but is no longer aboard. */
export const isExcluded = (member: { excluded?: unknown }) => !!member.excluded;

/** List candidates without granting membership. Older installations already have a row for some applicants. */
export function rosterMembers(data: Directory) {
  const byId = new Map(data.members.map(member => [member.id, member]));
  for (const { person } of data.hiring ?? []) {
    if (!byId.has(person.id)) byId.set(person.id, person);
  }
  return [...byId.values()].filter(member => !isExcluded(member));
}

export function assignedTo(directory: Directory, id: string) {
  return directory.members.filter(
    (member) => member.kind === "agent" && !isExcluded(member) && member.subscriptionId === id,
  );
}

export function agentsOnMachine(directory: Directory, id: string) {
  return directory.members.filter(
    (m) => m.kind === "agent" && !isExcluded(m) && machineFor(directory, m)?.id === id,
  );
}

export function machinesFor(d: Directory, s: Connection) {
  return d.machines.filter((m) => m.id === s.machineId);
}

export function providerSubtitle(s: Connection, localModel?: string) {
  const label = displayProvider(s.provider, localModel);
  // F100: the plan and the mail of the sign-in, by which one subscription is told from another.
  if (s.signIn) {
    const { mail, plan } = s.signIn;
    // The logo and the name say the program already.
    return [plan && plan.charAt(0).toUpperCase() + plan.slice(1), mail].filter(Boolean).join(" · ");
  }
  const name = displayName(s).trim().toLowerCase(),
    own = label.trim().toLowerCase();
  // A copy on another computer is named "Claude · Tablet": the provider is there already.
  return name === own || name.startsWith(own + " · ") ? undefined : label;
}

export function itemName(item: Item) {
  return "provider" in item ? displayName(item) : item.name;
}

export function subscriptionsFor(d: Directory, pc: Machine) {
  return d.subscriptions.filter((s) => machinesFor(d, s).some((m) => m.id === pc.id));
}

export function usedPercent(value?: number) {
  return value === undefined || !Number.isFinite(value)
    ? undefined
    : Math.max(0, Math.min(100, Math.round(value)));
}

// A confirmed profile belongs to one machine. Moving an agent moves both links.
// Model and effort are the provider's own: when the provider changes they are cleared here, in the open,
// never carried over (the server refuses a record that carries them).
export function bindMember(member: Member, connection?: Connection, previous?: Connection): Member {
  if (member.kind !== "agent") return member;
  const moved =
    member.subscriptionId !== connection?.id ||
    (!!member.machineId && member.machineId !== connection?.machineId);
  const next = { ...member, subscriptionId: connection?.id, machineId: connection?.machineId };
  // F45: another subscription chosen by hand ends the stay on a reserve; there is nothing to return to.
  if (member.subscriptionId !== connection?.id) {
    delete next.homeSubscriptionId;
    delete next.homeModel;
    delete next.homeEffort;
  }
  if (moved && (dynamicModels(connection?.provider) || (previous && previous.provider !== connection?.provider))) {
    const { model: _model, effort: _effort, ...rest } = next;
    return rest;
  }
  return compatibleMember(next, connection?.provider);
}

/** Whether a move dropped the member's own model or effort, so the host can say so. */
export const resetSettings = (before: Member, after: Member) =>
  (before.model !== undefined && after.model === undefined) ||
  (before.effort !== undefined && after.effort === undefined);

export function ownerName(
  directory: Directory,
  connection: Connection,
  fallback = "Владелец не выбран",
) {
  return (
    directory.members.find((m) => m.kind === "human" && m.id === connection.ownerId)?.name ?? fallback
  );
}

export function matches(directory: Directory, item: Item, query: string) {
  const term = query.trim().toLocaleLowerCase("ru");
  if (!term) return true;
  const terms = [item.name];
  if ("kind" in item) {
    const s = connectionFor(directory, item);
    terms.push(
      item.role,
      item.kind === "agent" ? "агент" : "человек",
      machineFor(directory, item)?.name ?? "",
    );
    if (s) terms.push(s.provider, displayProvider(s.provider), s.name, ownerName(directory, s));
    if (item.kind === "agent") {
      const selected = new Set(skillIds(item));
      terms.push(item.model ?? "", "agent", "agente", ...(item.skills ?? []));
      if (selected.size)
        for (const skill of listSkills(item, "en")) if (selected.has(skill.id)) terms.push(skill.search);
    } else terms.push("human", "pessoa");
    if (item.kind === "human") {
      for (const own of directory.subscriptions.filter((s) => s.ownerId === item.id))
        terms.push(own.name, own.provider, displayProvider(own.provider));
    }
  } else if ("provider" in item) {
    terms.push(
      item.provider,
      displayProvider(item.provider),
      ownerName(directory, item),
      ...machinesFor(directory, item).map((m) => m.name),
      ...assignedTo(directory, item.id).map((m) => m.name),
    );
  } else {
    terms.push(
      item.platform,
      ...subscriptionsFor(directory, item).map(displayName),
      ...agentsOnMachine(directory, item.id).map((m) => m.name),
    );
  }
  return terms.some((s) => s.toLocaleLowerCase("ru").includes(term));
}

/** F100: the record without these subscriptions: their agents stay with none, a reserve among them is taken off, and
 * no model will be chosen for who waited to be hired on them. */
export function withoutSubscriptions(data: Directory, ids: readonly string[]): Directory {
  const subscriptions = data.subscriptions
    .filter((s) => !ids.includes(s.id))
    .map((s) => {
      if (!s.reserveId || !ids.includes(s.reserveId)) return s;
      const { reserveId: _gone, ...rest } = s;
      return rest;
    });
  const members = data.members.map((m) => {
    if (m.subscriptionId && ids.includes(m.subscriptionId)) return bindMember(m);
    if (!m.homeSubscriptionId || !ids.includes(m.homeSubscriptionId)) return m;
    const { homeSubscriptionId: _id, homeModel: _model, homeEffort: _effort, ...stays } = m;
    return stays;
  });
  const hiring = data.hiring?.map((hire) => (ids.includes(hire.person.subscriptionId ?? "") ? { ...hire, unfit: true as const } : hire));
  return { ...data, subscriptions, members, ...(hiring && { hiring }) };
}

export type Destination = "subscriptionId" | "department";

export function moveMember(
  directory: Directory,
  memberId: string,
  field: Destination,
  target: string,
): Directory {
  const member = directory.members.find((m) => m.id === memberId);
  if (!member || member.kind !== "agent" || isExcluded(member) || member[field] === target) return directory;
  if (
    field === "subscriptionId" &&
    target &&
    !availableConnections(directory).some((s) => s.id === target)
  )
    return directory;
  // Empty department explicitly overrides the default supplied by the profile.
  const next =
    field === "department"
      ? { ...member, department: target }
      : bindMember(
          member,
          directory.subscriptions.find((s) => s.id === target),
          connectionFor(directory, member),
        );
  return { ...directory, members: put(directory.members, next) };
}
