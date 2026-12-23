import type { Member } from "@contract";
import type { DepartmentEvent, DepartmentEventMeta, ResourceMode } from "./client";
import type { DepartmentsWords } from "./copy";

function fill(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{([a-z]+)\}/g, (_, key: string) =>
    Object.hasOwn(vars, key) ? String(vars[key]) : "",
  );
}

/** Resolve a member identifier to a safe human-readable label in the current locale. */
export function resolveMemberLabel(
  id: string | null | undefined,
  lookup: readonly Member[],
  t: DepartmentsWords,
): string {
  const raw = id?.trim();
  if (!raw || raw.toLowerCase() === "не назначен") return t.unassigned;
  const member = lookup.find((m) => m.id === raw);
  if (member) {
    const name = member.name.trim();
    if (name) return name;
    const role = member.role.trim();
    if (role) return role;
  }
  const lowered = raw.toLowerCase();
  if (lowered === "captain") return t.captainFallback;
  if (lowered === "mira") return t.officerFallback;
  return t.memberFallback;
}

function parseLegacyMeta(kind: string, detail: string): DepartmentEventMeta | undefined {
  switch (kind) {
    case "created": {
      const m = /^Создан отдел «(.*)» \(ответственный:\s*(.*)\)$/.exec(detail);
      if (!m) return;
      return { departmentName: m[1]!, memberId: m[2]!.trim() };
    }
    case "order_added": {
      const m = /^(?:Поручение в очереди:\s*«(.*)»|Добавлено поручение\s*«(.*)»)$/.exec(detail);
      if (!m) return;
      return { orderTitle: m[1] ?? m[2] ?? "" };
    }
    case "lead_changed": {
      const m = /^Смена ответственного:\s*(.*?)\s*→\s*(.*)$/.exec(detail);
      if (!m) return;
      return { fromMemberId: m[1]!.trim(), toMemberId: m[2]!.trim() };
    }
    case "order_started": {
      const m = /^Поручение «(.*)» запущено \(([^)]*)\) на (общем ресурсе|выделенном посту)$/.exec(
        detail,
      );
      if (!m) return;
      const resourceMode: ResourceMode = m[3] === "выделенном посту" ? "dedicated" : "shared";
      return { orderTitle: m[1]!, memberId: m[2]!.trim(), resourceMode };
    }
    case "order_completed": {
      const m = /^Завершено поручение «(.*)»$/.exec(detail);
      if (!m) return;
      return { orderTitle: m[1]! };
    }
    case "workstation_lost": {
      const m = /^(?:Рабочее место потеряно|Доступ к рабочему ресурсу потерян): в ожидании переназначения (\d+)$/.exec(detail);
      if (!m) return;
      return { count: Number(m[1]) };
    }
    case "order_reassigned": {
      const m = /^Переназначено поручение «(.*)»:\s*(.*?)\s*→\s*(.*)$/.exec(detail);
      if (!m) return;
      return { orderTitle: m[1]!, fromMemberId: m[2]!.trim(), toMemberId: m[3]!.trim() };
    }
    default:
      return;
  }
}

function resourceModeText(mode: ResourceMode | undefined, t: DepartmentsWords): string {
  const label = mode === "dedicated" ? t.resourceDedicated : t.resourceShared;
  return label.toLowerCase();
}

/** Format a department history event strictly in the active UI locale with safe member fallbacks. */
export function formatDepartmentEvent(
  ev: DepartmentEvent,
  lookup: readonly Member[],
  t: DepartmentsWords,
): string {
  if (ev.kind === "workstation_restored") return t.evWorkstationRestored;
  const meta = ev.meta ?? parseLegacyMeta(ev.kind, ev.detail);
  if (!meta) return t.historyEventFallback;

  switch (ev.kind) {
    case "repository_added":
    case "repository_changed":
    case "repository_removed": {
      if (!meta.repositoryName) return t.historyEventFallback;
      const words = ev.kind === "repository_added" ? t.evRepositoryAdded
        : ev.kind === "repository_changed" ? t.evRepositoryChanged : t.evRepositoryRemoved;
      return fill(words, { name: meta.repositoryName, branch: meta.branch ?? "" });
    }
    case "created":
      if (!meta.departmentName) return t.historyEventFallback;
      return fill(t.evCreated, {
        name: meta.departmentName,
        member: resolveMemberLabel(meta.memberId, lookup, t),
      });
    case "order_added":
      if (!meta.orderTitle) return t.historyEventFallback;
      return fill(t.evOrderAdded, { title: meta.orderTitle });
    case "lead_changed":
      return fill(t.evLeadChanged, {
        from: resolveMemberLabel(meta.fromMemberId, lookup, t),
        to: resolveMemberLabel(meta.toMemberId, lookup, t),
      });
    case "order_started":
      if (!meta.orderTitle) return t.historyEventFallback;
      return fill(t.evOrderStarted, {
        title: meta.orderTitle,
        member: resolveMemberLabel(meta.memberId, lookup, t),
        mode: resourceModeText(meta.resourceMode, t),
      });
    case "order_completed":
      if (!meta.orderTitle) return t.historyEventFallback;
      return fill(t.evOrderCompleted, { title: meta.orderTitle });
    case "workstation_lost":
      if (typeof meta.count !== "number" || !Number.isFinite(meta.count))
        return t.historyEventFallback;
      return fill(t.evWorkstationLost, { count: meta.count });
    case "order_reassigned":
      if (!meta.orderTitle) return t.historyEventFallback;
      return fill(t.evOrderReassigned, {
        title: meta.orderTitle,
        from: resolveMemberLabel(meta.fromMemberId, lookup, t),
        to: resolveMemberLabel(meta.toMemberId, lookup, t),
      });
    default:
      return t.historyEventFallback;
  }
}
