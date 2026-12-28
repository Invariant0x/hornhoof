import { useState } from "react";
import { Button, Notice, Checkbox } from "#controls";
import { useCopy } from "#locale";
import type { PendingProjectToolProposal } from "./chat";
import { copy } from "./copy";
import {
  formatSources,
  isCodeError,
  versionPermissionsText,
} from "./labels";
import { useVersionSource } from "./source";
import { TrialSummary } from "./TrialSummary";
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
  const code = useVersionSource(proposal.tool.id, proposal.version);

  const ver = proposal.tool.versions.find((v) => v.version === proposal.version);
  if (!ver) return null;
  const hideRetry = Boolean(ver.lastTrial && isCodeError(ver.lastTrial));
  const needsConsent = ver.consentRequired;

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
          <Button type="button" disabled={code.loading} onClick={() => void code.toggle()}>
            {code.open ? t.hideSource : t.viewSource}
            {ver.sourceBytes ? ` (${ver.sourceBytes} ${t.bytesLabel})` : ""}
          </Button>
          {code.open && (
            <pre className={s.code}>
              {code.loading ? t.loadingSource : code.source ?? ""}
            </pre>
          )}
        </div>
      )}

      {proposal.error && <Notice error>{proposal.error}</Notice>}
      {ver.lastTrial && <TrialSummary trial={ver.lastTrial} t={t} />}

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
            {ver.lastTrial || proposal.error ? t.retryTrialBtn : t.trialBtn}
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
