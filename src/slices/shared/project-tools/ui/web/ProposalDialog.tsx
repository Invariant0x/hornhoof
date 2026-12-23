import { useState } from "react";
import { Button, Notice, Checkbox } from "#controls";
import { useCopy } from "#locale";
import type { PendingProjectToolProposal } from "./chat";
import { fetchVersionSource } from "./client";
import { copy } from "./copy";
import {
  formatSources,
  isCodeOrBlockedError,
  versionPermissionsText,
} from "./labels";
import { formatModuleOutput } from "./result";
import s from "./projectTools.module.css";

export type ProjectToolProposalDialogProps = {
  proposal: PendingProjectToolProposal;
  paused: boolean;
  busy: boolean;
  onRetryTrial: () => void;
  onActivate: (consentGranted: boolean) => void;
  onReject: () => void;
  onDismiss: () => void;
};

/** Compact preview card/dialog for a JS module proposal created from the first officer chat. */
export function ProjectToolProposalDialog({
  proposal,
  paused,
  busy,
  onRetryTrial,
  onActivate,
  onReject,
  onDismiss,
}: ProjectToolProposalDialogProps) {
  const t = useCopy(copy);
  const [consent, setConsent] = useState(false);
  const [showCode, setShowCode] = useState(false);
  const [sourceCode, setSourceCode] = useState<string>();
  const [loadingCode, setLoadingCode] = useState(false);

  const ver = proposal.tool.versions.find((v) => v.version === proposal.version);
  if (!ver) return null;
  const formatted = ver.lastTrial ? formatModuleOutput(ver.lastTrial) : undefined;
  const hasBlocked = Boolean(formatted && formatted.blockedSources.length > 0);
  const hideRetry = Boolean(formatted && isCodeOrBlockedError(formatted));
  const needsConsent = ver.consentRequired;

  async function toggleCode() {
    if (showCode) {
      setShowCode(false);
      return;
    }
    setShowCode(true);
    if (sourceCode !== undefined) return;
    setLoadingCode(true);
    try {
      const loaded = await fetchVersionSource(proposal.tool.id, proposal.version);
      setSourceCode(loaded.source);
    } catch {
      setSourceCode("");
    } finally {
      setLoadingCode(false);
    }
  }

  return (
    <section className={s.dialog} aria-label={t.proposalTitle}>
      <div className={s.header}>
        <div>
          <strong>
            {t.proposalTitle}: {proposal.tool.name} · v{ver.version}
          </strong>
          <p className={s.sub}>{ver.purpose}</p>
        </div>
        <span className={s.badge} data-active={proposal.initiator === "captain"}>
          {proposal.initiator === "captain" ? t.captainRequestBadge : t.officerProposalBadge}
        </span>
      </div>

      <p className={s.sub}>
        {t.inputs}: {formatSources(ver.inputs, t)} · {t.permissions}:{" "}
        {versionPermissionsText(ver, t)}
      </p>
      <p className={s.sub}>
        {t.verificationHint}: {ver.verificationHint}
      </p>

      {ver.sourceFile && (
        <div>
          <Button type="button" disabled={loadingCode} onClick={() => void toggleCode()}>
            {showCode ? t.hideSource : t.viewSource}
            {ver.sourceBytes ? ` (${ver.sourceBytes} ${t.bytesLabel})` : ""}
          </Button>
          {showCode && (
            <pre className={s.code}>
              {loadingCode ? t.loadingSource : sourceCode ?? ""}
            </pre>
          )}
        </div>
      )}

      {proposal.trialError && <Notice error>{proposal.trialError}</Notice>}
      {formatted && (
        <div className={s.trial}>
          <strong>
            {formatted.summary ||
              (formatted.passed
                ? t.jsonResultSummary
                : hasBlocked
                  ? t.trialBlocked
                  : t.trialCodeError)}
          </strong>
          {!formatted.passed && hasBlocked && formatted.summary && (
            <p className={s.sub}>{t.trialBlocked}</p>
          )}
          {!formatted.passed && !hasBlocked && (
            <p className={s.sub}>
              {t.trialCodeError}. {t.trialFixInChatHint}
            </p>
          )}
          {formatted.rows.length > 0 && (
            <ul>
              {formatted.rows.map((r, i) => (
                <li key={i}>
                  {r.label}: {r.value}
                </li>
              ))}
            </ul>
          )}
          {formatted.rawJson && <pre className={s.code}>{formatted.rawJson}</pre>}
          {formatted.truncated && <p className={s.sub}>{t.truncatedNote}</p>}
        </div>
      )}

      {needsConsent ? (
        <Checkbox className={s.checks} checked={consent} onChange={(e) => setConsent(e.target.checked)}>
          {t.consentLabel}
        </Checkbox>
      ) : (
        <p className={s.sub}>{t.noConsentNeeded}</p>
      )}

      <div className={s.row}>
        {!hideRetry && (
          <Button type="button" disabled={busy || paused} onClick={onRetryTrial}>
            {t.retryTrialBtn}
          </Button>
        )}
        <Button
          type="button"
          variant="primary"
          disabled={busy || paused || !ver.lastTrial?.passed || (needsConsent && !consent)}
          onClick={() => onActivate(needsConsent ? consent : false)}
        >
          {t.activateBtn}
        </Button>
        <Button type="button" disabled={busy} onClick={onReject}>
          {t.rejectBtn}
        </Button>
        <Button type="button" variant="ghost" disabled={busy} onClick={onDismiss}>
          {t.dismissBtn}
        </Button>
      </div>
    </section>
  );
}
