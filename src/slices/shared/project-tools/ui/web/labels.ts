import type { ToolKind, ToolVersion } from "./client";
import type { ProjectToolsWords } from "./copy";

export function kindLabel(kind: ToolKind, t: ProjectToolsWords): string {
  if (kind === "extension") return t.kindExtension;
  if (kind === "dashboard") return t.kindDashboard;
  return t.kindTool;
}

export function sourceLabel(source: string, t: ProjectToolsWords): string {
  switch (source) {
    case "goals":
      return t.srcGoals;
    case "subgoals":
      return t.srcSubgoals;
    case "tasks":
      return t.srcTasks;
    case "results":
      return t.srcResults;
    case "web":
      return t.srcWeb;
    default:
      return source;
  }
}

export function permissionLabel(perm: string, t: ProjectToolsWords): string {
  switch (perm) {
    case "read:goals":
      return t.permReadGoals;
    case "read:subgoals":
      return t.permReadSubgoals;
    case "read:tasks":
      return t.permReadTasks;
    case "read:results":
      return t.permReadResults;
    case "render:summary":
      return t.permRenderSummary;
    case "web:read":
      return t.permWebRead;
    case "export:local-report":
      return t.permExportReport;
    default:
      return perm;
  }
}

export function formatSources(list: readonly string[], t: ProjectToolsWords): string {
  return list.length ? list.map((s) => sourceLabel(s, t)).join(", ") : t.none;
}

export function formatPermissions(
  list: readonly string[],
  t: ProjectToolsWords,
  ensureWebRead = false,
): string {
  const perms = ensureWebRead && !list.includes("web:read") ? [...list, "web:read"] : list;
  return perms.length ? perms.map((p) => permissionLabel(p, t)).join(", ") : t.none;
}

export function versionPermissionsText(ver: Pick<ToolVersion, "permissions" | "sourceFile">, t: ProjectToolsWords): string {
  return formatPermissions(ver.permissions, t, Boolean(ver.sourceFile));
}
