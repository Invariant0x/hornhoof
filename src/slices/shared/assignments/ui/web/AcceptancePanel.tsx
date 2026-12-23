import { useState } from "react";
import { CheckCircle2, ShieldCheck } from "lucide-react";
import type { TaskAcceptance, TaskContribution, WorkItem } from "@contract";
import { Button } from "#controls";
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
}: {
  item: WorkItem;
  index: Index;
  disabled: boolean;
  onAccept: (contributions?: TaskContribution[]) => void;
  onError: (key: "invalidShares" | "failed") => void;
}) {
  const t = useCopy(copy);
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
      onAccept(draft);
      return;
    }
    onAccept();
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
      <Button variant="primary" disabled={disabled} onClick={submit}>
        <CheckCircle2 />
        {t.accept}
      </Button>
    </div>
  );
}
