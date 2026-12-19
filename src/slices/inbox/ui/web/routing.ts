import type { Directory, Member } from "@contract";

export type HierarchyCheck =
  | { ok: true }
  | { ok: false; cycle: readonly string[]; error: string };

export type RouteResult =
  | {
      ok: true;
      mode: "direct" | "manager" | "first-officer";
      recipient: Member;
      chain: readonly string[];
    }
  | {
      ok: false;
      reason:
        | "sender_not_found"
        | "recipient_not_found"
        | "self"
        | "cycle"
        | "missing_manager"
        | "no_manager";
      cycle?: readonly string[];
      error: string;
    };

function indexMembers(directory: Directory): Map<string, Member> {
  const byId = new Map<string, Member>();
  for (const member of directory.members) {
    byId.set(member.id, member);
  }
  return byId;
}

function detectChainCycle(
  startId: string,
  byId: ReadonlyMap<string, Member>,
): string[] | null {
  const index = new Map<string, number>();
  const path: string[] = [];
  let current: string | undefined = startId;

  while (current) {
    const seenAt = index.get(current);
    if (seenAt !== undefined) {
      return [...path.slice(seenAt), current];
    }
    index.set(current, path.length);
    path.push(current);
    const member = byId.get(current);
    if (!member?.managerId) {
      return null;
    }
    current = member.managerId;
  }
  return null;
}

export function validateHierarchy(directory: Directory): HierarchyCheck {
  const byId = indexMembers(directory);
  for (const member of directory.members) {
    const cycle = detectChainCycle(member.id, byId);
    if (cycle) {
      return {
        ok: false,
        cycle,
        error: `Обнаружен цикл в иерархии руководства: ${cycle.join(" → ")}`,
      };
    }
  }
  return { ok: true };
}

/**
 * Advisory recipient resolution:
 * - Any direct recipient (`directId`) in the directory is allowed (except self).
 * - Without `directId`, advises the sender's optional `Member.managerId` after cycle validation.
 */
export function resolveRecipient(
  directory: Directory,
  senderId: string,
  directId?: string,
): RouteResult {
  const byId = indexMembers(directory);
  const direct = directId?.trim();

  if (direct) {
    if (direct === senderId) {
      return {
        ok: false,
        reason: "self",
        error: "Нельзя отправить сообщение самому себе",
      };
    }
    const target = byId.get(direct);
    if (!target) {
      return {
        ok: false,
        reason: "recipient_not_found",
        error: "Адресат не найден в составе команды",
      };
    }
    return {
      ok: true,
      mode: "direct",
      recipient: target,
      chain: [senderId, target.id],
    };
  }

  const sender = byId.get(senderId);
  if (!sender) {
    return {
      ok: false,
      reason: "sender_not_found",
      error: "Отправитель не найден в составе команды",
    };
  }

  const cycle = detectChainCycle(sender.id, byId);
  if (cycle) {
    return {
      ok: false,
      reason: "cycle",
      cycle,
      error: `Обнаружен цикл в иерархии руководства: ${cycle.join(" → ")}`,
    };
  }

  const managerId = sender.managerId?.trim();
  if (!managerId) {
    return {
      ok: false,
      reason: "no_manager",
      error: "У участника не указан руководитель; выберите адресата напрямую",
    };
  }

  const manager = byId.get(managerId);
  if (!manager) {
    return {
      ok: false,
      reason: "missing_manager",
      error: "Указанный руководитель не найден в составе команды",
    };
  }

  return {
    ok: true,
    mode: "manager",
    recipient: manager,
    chain: [sender.id, manager.id],
  };
}
