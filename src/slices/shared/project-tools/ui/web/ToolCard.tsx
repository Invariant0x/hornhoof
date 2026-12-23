import { useState } from "react";
import { Button, Checkbox } from "#controls";
import {
  activateToolVersion,
  compareToolVersions,
  disableProjectTool,
  fetchVersionSource,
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
import {
  formatPermissions,
  formatSources,
  kindLabel,
  metricLabel,
  versionPermissionsText,
} from "./labels";
import { formatModuleOutput } from "./result";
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
    ver.status !== "rejected" &&
      ver.status !== "active" &&
      ver.lastTrial?.passed &&
      tool.activeVersion &&
      tool.activeVersion !== ver.version &&
      ver.activatedAt != null &&
      ver.permissions.every((p) => tool.grantedPermissions.includes(p)) &&
      (ver.initiator !== "officer" || ver.consentedAt != null),
  );
}

function needsExplicitConsent(tool: ProjectTool, ver: ToolVersion): boolean {
  if (ver.consentRequired || ver.initiator === "officer") return true;
  if (ver.sourceFile) return false;
  return ver.permissions.some((p) => !tool.grantedPermissions.includes(p));
}

export function TrialSummary({
  trial,
  t,
}: {
  trial: NonNullable<ToolVersion["lastTrial"]>;
  t: ProjectToolsWords;
}) {
  const formatted = formatModuleOutput(trial);
  const hasBlocked = formatted.blockedSources.length > 0;
  const heading =
    formatted.summary ||
    (formatted.passed ? t.jsonResultSummary : hasBlocked ? t.trialBlocked : t.trialCodeError);
  return (
    <div className={s.trial}>
      <strong>{heading}</strong>
      {!formatted.passed && hasBlocked && formatted.summary && (
        <p className={s.sub}>{t.trialBlocked}</p>
      )}
      {!formatted.passed && !hasBlocked && (
        <p className={s.sub}>
          {t.trialCodeError}. {t.trialFixInChatHint}
        </p>
      )}
      <p className={s.sub}>
        {t.usedSources}: {formatSources(formatted.usedSources, t)}
        {hasBlocked && ` · ${t.blockedSources}: ${formatSources(formatted.blockedSources, t)}`}
      </p>
      {formatted.rows.length > 0 && (
        <ul>
          {formatted.rows.map((r, idx) => (
            <li key={idx}>
              {r.label}: {r.value}
            </li>
          ))}
        </ul>
      )}
      {formatted.rawJson && <pre className={s.code}>{formatted.rawJson}</pre>}
      {formatted.truncated && <p className={s.sub}>{t.truncatedNote}</p>}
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
  const [openSources, setOpenSources] = useState<Record<number, boolean>>({});
  const [sources, setSources] = useState<Record<number, string>>({});
  const [loadingSource, setLoadingSource] = useState<Record<number, boolean>>({});
  const latest = tool.versions[tool.versions.length - 1];

  const applyAndClearDiff = (rev: number, updated: ProjectTool) => {
    setDiff(undefined);
    apply(rev, updated);
  };

  async function toggleSource(version: number) {
    if (openSources[version]) {
      setOpenSources((prev) => ({ ...prev, [version]: false }));
      return;
    }
    setOpenSources((prev) => ({ ...prev, [version]: true }));
    if (sources[version] !== undefined) return;
    setLoadingSource((prev) => ({ ...prev, [version]: true }));
    try {
      const res = await fetchVersionSource(tool.id, version);
      setSources((prev) => ({ ...prev, [version]: res.source }));
    } catch {
      setSources((prev) => ({ ...prev, [version]: "" }));
    } finally {
      setLoadingSource((prev) => ({ ...prev, [version]: false }));
    }
  }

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
                  if (latest.sourceFile) {
                    const loaded =
                      sources[latest.version] ??
                      (await fetchVersionSource(tool.id, latest.version, signal)).source;
                    const res = await proposeToolVersion(
                      tool.id,
                      revision,
                      {
                        initiator: "captain",
                        purpose: `${latest.purpose} (v${latest.version + 1})`,
                        inputs: latest.inputs,
                        permissions: latest.permissions,
                        verificationHint: latest.verificationHint,
                        source: loaded,
                      },
                      signal,
                    );
                    applyAndClearDiff(res.revision, res.tool);
                    return;
                  }
                  const canTasks =
                    latest.inputs.includes("tasks") && latest.permissions.includes("read:tasks");
                  const baseMetric = latest.spec?.metric ?? "completion_rate";
                  const nextMetric: SandboxMetric = canTasks
                    ? baseMetric === "completion_rate"
                      ? "status_counts"
                      : "completion_rate"
                    : baseMetric;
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

      {tool.versions.map((ver) => {
        const requireConsent = needsExplicitConsent(tool, ver);
        return (
          <div className={s.version} key={ver.version}>
            <div className={s.header}>
              <div>
                <strong>
                  v{ver.version} · {statusLabel(ver.status, t)}
                  {ver.sourceFile ? ` · ${t.jsModuleBadge}` : ""}
                </strong>
                <p className={s.sub}>
                  {ver.purpose} — {ver.verificationHint}
                </p>
                <p className={s.sub}>
                  {t.inputs}: {formatSources(ver.inputs, t)} · {t.permissions}:{" "}
                  {versionPermissionsText(ver, t)}
                  {ver.sourceBytes !== undefined
                    ? ` · ${t.sourceSize}: ${ver.sourceBytes} ${t.bytesLabel}`
                    : ""}
                </p>
                {ver.rejectReason && (
                  <p className={s.sub}>
                    {t.rejectReason}: {ver.rejectReason}
                  </p>
                )}
              </div>
              {ver.sourceFile && (
                <Button
                  type="button"
                  disabled={!!loadingSource[ver.version]}
                  onClick={() => void toggleSource(ver.version)}
                >
                  {openSources[ver.version] ? t.hideSource : t.viewSource}
                </Button>
              )}
            </div>

            {ver.sourceFile && openSources[ver.version] && (
              <pre className={s.code}>
                {loadingSource[ver.version] ? t.loadingSource : sources[ver.version] ?? ""}
              </pre>
            )}

            {ver.lastTrial && <TrialSummary trial={ver.lastTrial} t={t} />}

            {owner && ver.status !== "rejected" && ver.status !== "active" && (
              <div className={s.row}>
                {(ver.status === "draft" || ver.status === "tested") && (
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
                )}

                {requireConsent ? (
                  <Checkbox
                    className={s.checks}
                    checked={!!consents[ver.version]}
                    onChange={(e) => setConsents((prev) => ({ ...prev, [ver.version]: e.target.checked }))}
                  >
                    {t.consentLabel}
                  </Checkbox>
                ) : (
                  ver.sourceFile && <span className={s.sub}>{t.noConsentNeeded}</span>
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
                        requireConsent ? !!consents[ver.version] : false,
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
              </div>
            )}
          </div>
        );
      })}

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
