import type { Directory, Member } from "@contract";
import { ARCHITECT_SKILL, holdsSkill } from "../../../../../../shared/crew/ui/web";
import type { Contact } from "./communications";

export type Department = { id: string; name: string; leadId?: string };
export type TeamSource = {
  teamDirectory?: Directory;
  teamDepartments?: readonly Department[];
};
export type Person = Pick<Member, "kind" | "name" | "id" | "role" | "model" | "managerId"> & {
  ownerId?: string;
  service?: string;
  department?: string;
  contact?: Contact;
  /** Holds the standing duty that checks the others' work. */
  reviewer?: boolean;
};
export type Branch = {
  key: string;
  person?: Person;
  department?: Department;
  link?: "owner" | "manager" | "member";
  children: Branch[];
};
export type Team = {
  people: ReadonlyMap<string, Person>;
  departments: Department[];
  roots: Branch[];
  byDepartment: Branch[];
};

const individual = (person: Person): Branch => ({ key: "member:" + person.id, person, children: [] });

/** The chain of command is explicit. A subscription owner is a separate,
 * dashed link, never a substitute for a missing supervisor. */
function reportingLines(people: Map<string, Person>): Branch[] {
  const nodes = new Map(Array.from(people, ([id, person]) => [id, individual(person)]));
  const roots: Branch[] = [];
  for (const [id, node] of nodes) {
    const p = people.get(id)!;
    const parentId = p.managerId ?? p.ownerId;
    const parent = parentId && nodes.get(parentId);
    if (!parent || wouldLoop(people, id, parentId) || p.kind === "human") {
      roots.push(node);
      continue;
    }
    parent.children.push(node);
    node.link = p.managerId ? "manager" : "owner";
  }
  return roots;
}

function wouldLoop(people: Map<string, Person>, child: string, id: string) {
  const seen = new Set([child]);
  let next: string | undefined = id;
  while (next) {
    if (seen.has(next)) return true;
    seen.add(next);
    const parent: Person | undefined = people.get(next);
    next = parent?.managerId;
  }
  return false;
}

function departmentLines(people: Map<string, Person>, departments: Department[]): Branch[] {
  const groups = new Map<string, Branch>();
  for (const department of departments) {
    groups.set(department.id, { key: "unit:" + department.id, department, children: [] });
  }
  const free: Branch = { key: "unassigned", children: [] };
  for (const person of people.values()) {
    if (person.kind !== "agent") continue;
    const unit = (person.department && groups.get(person.department)) || free;
    const member = individual(person);
    member.link = "member";
    unit.children.push(member);
  }
  return [...groups.values(), ...(free.children.length ? [free] : [])];
}

/** One department whatever the case or the Russian yo, as the server counts them. */
const fold = (name = "") => name.trim().toLowerCase().replaceAll("ё", "е");

/** Pure projection. No requests, work scheduling, access decisions or changes to the roster. */
export function teamGraph(
  directory: Directory,
  contacts: Record<string, Contact>,
  departments: readonly Department[] = [],
): Team {
  const visible = directory.members.filter((p) => !p.excluded && (p.kind === "human" || Object.hasOwn(contacts, p.id)));
  const ids = new Set(visible.map((p) => p.id));
  const owners = new Set(visible.filter((p) => p.kind === "human").map((p) => p.id));
  const plans = new Map(directory.subscriptions.map((s) => [s.id, s]));
  const units = departments.map(({ id, name, leadId }) => ({ id, name, leadId: leadId && ids.has(leadId) ? leadId : undefined }));
  const people = new Map<string, Person>();
  for (const member of visible) {
    const { id, name, role, kind, model, managerId, department } = member;
    const plan = member.subscriptionId ? plans.get(member.subscriptionId) : undefined;
    const ownerId = plan && owners.has(plan.ownerId) ? plan.ownerId : undefined;
    let unit = units.find((d) => d.id === department) ?? units.find((d) => fold(d.name) === fold(department));
    if (!unit && department?.trim()) {
      unit = { id: department, name: department, leadId: undefined };
      units.push(unit);
    }
    people.set(id, {
      id, name, role, kind, model, managerId, ownerId, service: plan?.name, department: unit?.id,
      contact: kind === "agent" ? contacts[id] : undefined,
      reviewer: holdsSkill(member, ARCHITECT_SKILL),
    });
  }
  return { people, departments: units, roots: reportingLines(people), byDepartment: departmentLines(people, units) };
}

export function matchingBranches(branches: Branch[], search: string): Branch[] {
  const needle = search.trim().toLocaleLowerCase();
  if (!needle) return branches;
  return branches.flatMap((item) => {
    const p = item.person;
    const text = [item.department?.name, p?.name, p?.role, p?.service, p?.model, p?.contact?.task];
    if (text.some((part) => part?.toLocaleLowerCase().includes(needle))) return [item];
    const children = matchingBranches(item.children, search);
    return children.length ? [{ ...item, children }] : [];
  });
}
