import { useState } from "react";
import { Button, Checkbox } from "#controls";
import { press, type ToolActions } from "./actions";
import {
  activateToolVersion,
  rejectToolVersion,
  rollbackProjectTool,
  runToolTrial,
  type ProjectTool,
  type ToolVersion,
} from "./client";
import type { ProjectToolsWords } from "./copy";
import { formatSources, versionPermissionsText } from "./labels";
import { useVersionSource } from "./source";
import { TrialSummary } from "./TrialSummary";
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

export function VersionRow({
  ver,
  applyAndClearDiff,
  ...actions
}: ToolActions & { ver: ToolVersion; applyAndClearDiff: ToolActions["apply"] }) {
  const { tool, revision, owner, paused, busy, snapshot, t, run, apply } = actions;
  const [consent, setConsent] = useState(false);
  const code = useVersionSource(tool.id, ver.version);
  const requireConsent = needsExplicitConsent(tool, ver);
  // The consent was given for one activation: an activated or rejected version asks again.
  const settle: ToolActions["apply"] = (rev, updated) => {
    setConsent(false);
    applyAndClearDiff(rev, updated);
  };
  return (
    <div className={s.version}>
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
            disabled={code.loading}
            onClick={() => void code.toggle()}
          >
            {code.open ? t.hideSource : t.viewSource}
          </Button>
        )}
      </div>

      {ver.sourceFile && code.open && (
        <pre className={s.code}>
          {code.loading ? t.loadingSource : code.source ?? ""}
        </pre>
      )}

      {ver.lastTrial && <TrialSummary trial={ver.lastTrial} t={t} withSources />}

      {owner && ver.status !== "rejected" && ver.status !== "active" && (
        <div className={s.row}>
          {(ver.status === "draft" || ver.status === "tested") && (
            <Button
              type="button"
              disabled={busy || paused}
              onClick={press(run, apply, (signal) =>
                runToolTrial(tool.id, ver.version, revision, snapshot, signal),
              )}
            >
              {t.trialBtn}
            </Button>
          )}

          {requireConsent ? (
            <Checkbox
              className={s.checks}
              checked={consent}
              onChange={(e) => setConsent(e.target.checked)}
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
            onClick={press(run, settle, (signal) =>
              activateToolVersion(tool.id, ver.version, revision, requireConsent && consent, signal),
            )}
          >
            {t.activateBtn}
          </Button>
          {canRollbackVersion(tool, ver) && (
            <Button
              type="button"
              disabled={busy}
              onClick={press(run, applyAndClearDiff, (signal) =>
                rollbackProjectTool(tool.id, revision, ver.version, signal),
              )}
            >
              {t.rollbackBtn} → v{ver.version}
            </Button>
          )}
          <Button
            type="button"
            disabled={busy}
            onClick={press(run, settle, (signal) =>
              rejectToolVersion(tool.id, ver.version, revision, undefined, signal),
            )}
          >
            {t.rejectBtn}
          </Button>
        </div>
      )}
    </div>
  );
}
