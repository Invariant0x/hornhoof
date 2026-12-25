import { useState } from "react";
import { say } from "#api";
import { Button } from "#controls";
import { useLocale } from "#locale";
import { press, type ToolActions } from "./actions";
import {
  compareToolVersions,
  disableProjectTool,
  fetchVersionSource,
  proposeToolVersion,
  type ProjectTool,
  type ProposeVersionPayload,
  type SandboxMetric,
  type ToolVersion,
  type VersionDiff,
} from "./client";
import { formatPermissions, kindLabel, metricLabel } from "./labels";
import { VersionRow } from "./VersionRow";
import s from "./projectTools.module.css";

/** What "New version" proposes after `latest`: its code once more, or the other built-in preview. */
async function nextVersion(
  toolId: string,
  latest: ToolVersion,
  signal: AbortSignal,
): Promise<ProposeVersionPayload> {
  const same = {
    initiator: "captain" as const,
    purpose: `${latest.purpose} (v${latest.version + 1})`,
    inputs: latest.inputs,
    permissions: latest.permissions,
    verificationHint: latest.verificationHint,
  };
  if (latest.sourceFile) {
    return { ...same, source: (await fetchVersionSource(toolId, latest.version, signal)).source };
  }
  const canTasks = latest.inputs.includes("tasks") && latest.permissions.includes("read:tasks");
  const metric = latest.spec?.metric ?? "completion_rate";
  const other: SandboxMetric = metric === "completion_rate" ? "status_counts" : "completion_rate";
  return { ...same, spec: { metric: canTasks ? other : metric } };
}

/** The last events of a tool; the server's sentences are said in the screen's language. */
function History({ tool, t }: Pick<ToolActions, "tool" | "t">) {
  const { language } = useLocale();
  return (
    <div>
      <strong>{t.history}</strong>
      <ul className={s.history}>
        {tool.history.slice(-6).map((ev) => (
          <li key={ev.id}>{say(ev.detail, language)}</li>
        ))}
      </ul>
    </div>
  );
}

export function ToolCard(actions: ToolActions) {
  const { tool, revision, owner, paused, busy, t, run, apply } = actions;
  const [diff, setDiff] = useState<VersionDiff>();
  const latest = tool.versions[tool.versions.length - 1];

  const applyAndClearDiff = (rev: number, updated: ProjectTool) => {
    setDiff(undefined);
    apply(rev, updated);
  };

  return (
    <article className={s.card}>
      <div className={s.header}>
        <div>
          <h3>{tool.name}</h3>
          <p className={s.sub}>
            {kindLabel(tool.kind, t)} · {t.permissions}:{" "}
            {formatPermissions(
              tool.grantedPermissions,
              t,
              Boolean(tool.versions.find((v) => v.version === tool.activeVersion)?.sourceFile),
            )}
          </p>
        </div>
        <div className={s.row}>
          <span className={s.badge} data-active={!!tool.activeVersion}>
            {tool.activeVersion ? `${t.activeBadge} · v${tool.activeVersion}` : t.inactiveBadge}
          </span>
          {owner && tool.activeVersion && (
            <Button
              type="button"
              disabled={busy}
              onClick={press(run, applyAndClearDiff, (signal) =>
                disableProjectTool(tool.id, revision, signal),
              )}
            >
              {t.disableBtn}
            </Button>
          )}
          {owner && latest && (
            <Button
              type="button"
              disabled={busy || paused}
              onClick={press(run, applyAndClearDiff, async (signal) =>
                proposeToolVersion(tool.id, revision, await nextVersion(tool.id, latest, signal), signal),
              )}
            >
              {t.newVersionBtn}
            </Button>
          )}
          {tool.versions.length >= 2 && (
            <Button
              type="button"
              disabled={busy}
              onClick={() =>
                void run(async (signal) => {
                  const prev = tool.versions[tool.versions.length - 2]!;
                  setDiff(await compareToolVersions(tool.id, prev.version, latest!.version, signal));
                })
              }
            >
              {t.compareBtn}
            </Button>
          )}
        </div>
      </div>

      {diff && (
        <div className={s.diff}>
          <strong>
            {t.diffTitle}: v{diff.fromVersion} → v{diff.toVersion}
          </strong>
          {(diff.fromMetric || diff.toMetric) && (
            <span>
              {t.metric}: {metricLabel(diff.fromMetric, t)} → {metricLabel(diff.toMetric, t)}
            </span>
          )}
          {(diff.fromSourceSha256 || diff.toSourceSha256) && (
            <span>
              {diff.sourceChanged ? t.sourceChanged : t.sourceUnchanged}
              {` (${diff.fromSourceBytes ?? 0} ${t.bytesLabel} → ${diff.toSourceBytes ?? 0} ${t.bytesLabel})`}
            </span>
          )}
          <span>
            {t.addedPerms}: {formatPermissions(diff.addedPermissions, t)}
          </span>
          <span>
            {t.removedPerms}: {formatPermissions(diff.removedPermissions, t)}
          </span>
        </div>
      )}

      {tool.versions.map((ver) => (
        <VersionRow key={ver.version} {...actions} ver={ver} applyAndClearDiff={applyAndClearDiff} />
      ))}

      {tool.history.length > 0 && <History tool={tool} t={t} />}
    </article>
  );
}
