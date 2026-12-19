import { useState } from "react";
import { Button } from "#controls";
import {
  activateToolVersion,
  compareToolVersions,
  disableProjectTool,
  proposeToolVersion,
  rejectToolVersion,
  rollbackProjectTool,
  runToolTrial,
  type ProjectTool,
  type SandboxMetric,
  type SandboxSnapshot,
  type ToolVersion,
  type VersionDiff,
} from "./client";
import type { ProjectToolsWords } from "./copy";
import s from "./projectTools.module.css";

function statusLabel(status: ToolVersion["status"], t: ProjectToolsWords) {
  switch (status) {
    case "tested":
      return t.statusTested;
    case "active":
      return t.statusActive;
    case "rejected":
      return t.statusRejected;
    case "disabled":
      return t.statusDisabled;
    case "rolled_back":
      return t.statusRolledBack;
    default:
      return t.statusDraft;
  }
}

function canRollbackVersion(tool: ProjectTool, ver: ToolVersion): boolean {
  return Boolean(
    ver.lastTrial?.passed &&
      tool.activeVersion &&
      tool.activeVersion !== ver.version &&
      ver.activatedAt != null &&
      ver.permissions.every((p) => tool.grantedPermissions.includes(p)),
  );
}

function TrialSummary({ trial, t }: { trial: NonNullable<ToolVersion["lastTrial"]>; t: ProjectToolsWords }) {
  return (
    <div className={s.trial}>
      <strong>{trial.summary}</strong>
      {!trial.passed && <p className={s.sub}>{t.trialBlocked}</p>}
      <p className={s.sub}>
        {t.usedSources}: {trial.usedSources.join(", ") || t.none}
        {trial.blockedSources.length > 0 && ` · ${t.blockedSources}: ${trial.blockedSources.join(", ")}`}
      </p>
      <ul>
        {trial.rows.map((r, idx) => (
          <li key={idx}>
            {r.label}: {r.value}
          </li>
        ))}
      </ul>
      {trial.truncated && <p className={s.sub}>{t.truncatedNote}</p>}
    </div>
  );
}

type Props = {
  tool: ProjectTool;
  revision: number;
  owner: boolean;
  paused: boolean;
  busy: boolean;
  snapshot: SandboxSnapshot;
  t: ProjectToolsWords;
  run: (fn: (signal: AbortSignal) => Promise<void>) => Promise<void>;
  apply: (rev: number, updated: ProjectTool) => void;
};

export function ToolCard({ tool, revision, owner, paused, busy, snapshot, t, run, apply }: Props) {
  const [consents, setConsents] = useState<Record<number, boolean>>({});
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
            {tool.kind} · {t.permissions}: {tool.grantedPermissions.join(", ") || t.none}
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
              onClick={() =>
                void run(async (signal) => {
                  const res = await disableProjectTool(tool.id, revision, signal);
                  applyAndClearDiff(res.revision, res.tool);
                })
              }
            >
              {t.disableBtn}
            </Button>
          )}
          {owner && latest && (
            <Button
              type="button"
              disabled={busy || paused}
              onClick={() =>
                void run(async (signal) => {
                  const canTasks =
                    latest.inputs.includes("tasks") && latest.permissions.includes("read:tasks");
                  const nextMetric: SandboxMetric = canTasks
                    ? latest.spec.metric === "completion_rate"
                      ? "status_counts"
                      : "completion_rate"
                    : latest.spec.metric;
                  const res = await proposeToolVersion(
                    tool.id,
                    revision,
                    {
                      initiator: "captain",
                      purpose: `${latest.purpose} (v${latest.version + 1})`,
                      inputs: latest.inputs,
                      permissions: latest.permissions,
                      verificationHint: latest.verificationHint,
                      spec: { metric: nextMetric },
                    },
                    signal,
                  );
                  applyAndClearDiff(res.revision, res.tool);
                })
              }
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
                  const cur = tool.versions[tool.versions.length - 1]!;
                  const cmp = await compareToolVersions(tool.id, prev.version, cur.version, signal);
                  setDiff(cmp);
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
          <span>
            {t.metric}: {diff.fromMetric} → {diff.toMetric}
          </span>
          <span>
            {t.addedPerms}: {diff.addedPermissions.join(", ") || t.none}
          </span>
          <span>
            {t.removedPerms}: {diff.removedPermissions.join(", ") || t.none}
          </span>
        </div>
      )}

      {tool.versions.map((ver) => (
        <div className={s.version} key={ver.version}>
          <div className={s.header}>
            <div>
              <strong>
                v{ver.version} · {statusLabel(ver.status, t)}
              </strong>
              <p className={s.sub}>
                {ver.purpose} — {ver.verificationHint}
              </p>
              <p className={s.sub}>
                {t.inputs}: {ver.inputs.join(", ")} · {t.permissions}: {ver.permissions.join(", ")}
              </p>
              {ver.rejectReason && (
                <p className={s.sub}>
                  {t.rejectReason}: {ver.rejectReason}
                </p>
              )}
            </div>
          </div>

          {ver.lastTrial && <TrialSummary trial={ver.lastTrial} t={t} />}

          {owner && ver.status !== "rejected" && (
            <div className={s.row}>
              <Button
                type="button"
                disabled={busy || paused}
                onClick={() =>
                  void run(async (signal) => {
                    const res = await runToolTrial(tool.id, ver.version, revision, snapshot, signal);
                    apply(res.revision, res.tool);
                  })
                }
              >
                {t.trialBtn}
              </Button>

              {ver.status !== "active" && (
                <>
                  {(ver.consentRequired ||
                    ver.initiator === "officer" ||
                    ver.permissions.some((p) => !tool.grantedPermissions.includes(p))) && (
                    <label className={s.checks}>
                      <input
                        type="checkbox"
                        checked={!!consents[ver.version]}
                        onChange={(e) =>
                          setConsents((prev) => ({ ...prev, [ver.version]: e.target.checked }))
                        }
                      />
                      {t.consentLabel}
                    </label>
                  )}
                  <Button
                    type="button"
                    variant="primary"
                    disabled={busy || paused || !ver.lastTrial?.passed}
                    onClick={() =>
                      void run(async (signal) => {
                        const res = await activateToolVersion(
                          tool.id,
                          ver.version,
                          revision,
                          !!consents[ver.version],
                          signal,
                        );
                        setConsents((prev) => {
                          const { [ver.version]: _done, ...rest } = prev;
                          return rest;
                        });
                        applyAndClearDiff(res.revision, res.tool);
                      })
                    }
                  >
                    {t.activateBtn}
                  </Button>
                  {canRollbackVersion(tool, ver) && (
                    <Button
                      type="button"
                      disabled={busy}
                      onClick={() =>
                        void run(async (signal) => {
                          const res = await rollbackProjectTool(tool.id, revision, ver.version, signal);
                          applyAndClearDiff(res.revision, res.tool);
                        })
                      }
                    >
                      {t.rollbackBtn} → v{ver.version}
                    </Button>
                  )}
                  <Button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      void run(async (signal) => {
                        const res = await rejectToolVersion(tool.id, ver.version, revision, undefined, signal);
                        setConsents((prev) => {
                          const { [ver.version]: _done, ...rest } = prev;
                          return rest;
                        });
                        applyAndClearDiff(res.revision, res.tool);
                      })
                    }
                  >
                    {t.rejectBtn}
                  </Button>
                </>
              )}
            </div>
          )}
        </div>
      ))}

      {tool.history.length > 0 && (
        <div>
          <strong>{t.history}</strong>
          <ul className={s.history}>
            {tool.history.slice(-6).map((ev) => (
              <li key={ev.id}>{ev.detail}</li>
            ))}
          </ul>
        </div>
      )}
    </article>
  );
}
