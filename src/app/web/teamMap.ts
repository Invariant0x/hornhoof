import type { Connection, Directory, Machine, Member } from "@contract";

/** A member as the captain's team map may see it: who, where, under whom; never their prompt or skill instructions. */
function publicMember(m: Member): Member {
  const { id, name, role, kind, subscriptionId, machineId, department, managerId, model, effort, photo, avatar, excluded } = m;
  // A skill of one's own counts for a duty by its id; its words stay behind.
  const skills = m.customSkills?.length ? [...(m.skills ?? []), ...m.customSkills.map((c) => c.id)] : m.skills;
  return { id, name, role, kind, subscriptionId, machineId, department, managerId, model, effort, skills, photo, avatar, excluded };
}

function publicConnection(c: Connection): Connection {
  const { profileId, id, name, provider, ownerId, machineId, enabled, limits } = c;
  return { profileId, id, name, provider, ownerId, machineId, enabled, limits };
}

function publicMachine(m: Machine): Machine {
  const { id, name, platform, online, ownerId } = m;
  return { id, name, platform, online, ownerId };
}

/** F92: the public projection of the directory for the 2D team map (members, subscriptions, managerId links). */
export function teamDirectoryOf(directory: Directory): Directory {
  return {
    members: directory.members.map(publicMember),
    subscriptions: directory.subscriptions.map(publicConnection),
    machines: directory.machines.map(publicMachine),
  };
}

export type TeamDepartment = { id: string; name: string; leadId?: string };

/** F92: the departments the host already loaded, reduced to what the map draws; no request of its own. */
export function teamDepartmentsOf(loaded: readonly { id: string; name: string; leadId?: string }[]): readonly TeamDepartment[] {
  return loaded.map(({ id, name, leadId }) => (leadId ? { id, name, leadId } : { id, name }));
}
