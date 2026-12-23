import { useState } from "react";
import { CheckCircle2, ShieldCheck } from "lucide-react";
import type { TaskAcceptance, TaskContribution, WorkItem } from "@contract";
import { Button, Field } from "#controls";
import { useCopy, useLocale } from "#locale";
import { copy } from "./copy";
import {
  eligibleContributors,
  equalContributions,
  validateContributions,
  type Index,
} from "./model";
import s from "./tracker.module.css";

function formatShares(shares: readonly TaskContribution[], index: Index): string {
  return shares
    .map((entry) => `${index.people.get(entry.memberId)?.name || entry.memberId} ${entry.share}%`)
    .join(" · ");
}

export function AcceptedSummary({
  acceptance,
  index,
}: {
  acceptance: TaskAcceptance;
  index: Index;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const date = acceptance.acceptedAt > 0 ? new Date(acceptance.acceptedAt) : null;
  return (
    <section className={s.accepted} aria-label={t.acceptedTitle}>
      <div className={s.acceptedHead}>
        <ShieldCheck aria-hidden />
        <strong>{t.acceptedTitle}</strong>
        {date && Number.isFinite(date.getTime()) && (
          <time dateTime={date.toISOString()}>
            {date.toLocaleString(language, { dateStyle: "short", timeStyle: "short" })}
          </time>
        )}
      </div>
      {acceptance.difficulty !== undefined && (
        <p className={s.acceptedMeta}>
          {t.acceptedDifficulty}: <b>{acceptance.difficulty}/10</b>
        </p>
      )}
      {acceptance.contributions.length > 0 && (
        <p className={s.acceptedMeta}>
          {t.contributionShares}: <span>{formatShares(acceptance.contributions, index)}</span>
        </p>
      )}
    </section>
  );
}

function ShareEditor({
  equal,
  draft,
  adjusting,
  disabled,
  index,
  onToggle,
  onReset,
  onChange,
}: {
  equal: TaskContribution[];
  draft: TaskContribution[];
  adjusting: boolean;
  disabled: boolean;
  index: Index;
  onToggle: () => void;
  onReset: () => void;
  onChange: (memberId: string, raw: string) => void;
}) {
  const t = useCopy(copy);
  return (
    <div className={s.shareRow}>
      <small className={s.shareSummary}>
        {t.contributionShares}: {formatShares(adjusting ? draft : equal, index)}
      </small>
      <div className={s.shareActions}>
        <button type="button" className={s.shareLink} disabled={disabled} onClick={onToggle}>
          {adjusting ? t.splitEqually : t.adjustShares}
        </button>
        {adjusting && (
          <button type="button" className={s.shareLink} disabled={disabled} onClick={onReset}>
            {t.reset}
          </button>
        )}
      </div>
      {adjusting && (
        <div className={s.shareInputs}>
          {draft.map((entry) => (
            <label key={entry.memberId} className={s.shareField}>
              <span>{index.people.get(entry.memberId)?.name || entry.memberId}</span>
              <input
                type="number"
                min={1}
                max={100}
                step={1}
                value={entry.share || ""}
                onChange={(e) => onChange(entry.memberId, e.target.value)}
              />
              <b>%</b>
            </label>
          ))}
          <small className={s.shareHint}>{t.sharesHint}</small>
        </div>
      )}
    </div>
  );
}

export function AcceptControls({
  item,
  index,
  disabled,
  onAccept,
  onError,
  needsMark = false,
}: {
  item: WorkItem;
  index: Index;
  disabled: boolean;
  onAccept: (contributions?: TaskContribution[], withoutReview?: string) => void;
  onError: (key: "invalidShares" | "failed") => void;
  /** F91: a development task without a valid review; the owner may accept it only by hand, with a reason. */
  needsMark?: boolean;
}) {
  const t = useCopy(copy);
  const [reason, setReason] = useState("");
  const mark = needsMark ? reason.trim() : undefined;
  const allowed = eligibleContributors(item);
  const equal = equalContributions(item.ownerIds, item.output?.agentId);
  const [adjusting, setAdjusting] = useState(false);
  const [draft, setDraft] = useState<TaskContribution[]>(equal);
  const setShare = (memberId: string, raw: string) => {
    const num = Number(raw);
    const share = raw === "" || !Number.isFinite(num) ? 0 : Math.trunc(num);
    setDraft((prev) => prev.map((row) => (row.memberId === memberId ? { ...row, share } : row)));
  };
  const submit = () => {
    if (allowed.length > 1 && adjusting) {
      if (!validateContributions(draft, allowed)) {
        onError("invalidShares");
        return;
      }
      onAccept(draft, mark);
      return;
    }
    onAccept(undefined, mark);
  };
  return (
    <div className={s.acceptBox}>
      {allowed.length > 1 && (
        <ShareEditor
          equal={equal}
          draft={draft}
          adjusting={adjusting}
          disabled={disabled}
          index={index}
          onToggle={() => {
            if (!adjusting) setDraft(equal);
            setAdjusting(!adjusting);
          }}
          onReset={() => setDraft(equal)}
          onChange={setShare}
        />
      )}
      {needsMark && (
        <div className={s.withoutReview}>
          <p role="note">{t.noValidReview}</p>
          <Field
            multiline
            label={t.withoutReviewReason}
            rows={2}
            value={reason}
            maxLength={1000}
            onChange={(e) => setReason(e.target.value)}
          />
        </div>
      )}
      <Button variant="primary" disabled={disabled || (needsMark && !mark)} onClick={submit}>
        <CheckCircle2 />
        {needsMark ? t.acceptWithoutReview : t.accept}
      </Button>
    </div>
  );
}

/**
 * F07 (97, 103): a task with a repository is not accepted while nothing confirms the project's checks
 * (the executor does not run the tests) and never by hand past the review. The card says so and offers
 * no way round; where the work is merged and sent is told by the copy's card.
 */
export function AcceptClosed() {
  const t = useCopy(copy);
  return (
    <div className={s.acceptBox}>
      <p role="note">{t.acceptClosed}</p>
      <Button variant="primary" disabled onClick={() => undefined}>
        <CheckCircle2 />
        {t.accept}
      </Button>
    </div>
  );
}
