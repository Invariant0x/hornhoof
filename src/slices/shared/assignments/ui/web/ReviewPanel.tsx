import { useState } from "react";
import { SearchCheck } from "lucide-react";
import type { Directory, WorkItem } from "@contract";
import { Button, Select } from "#controls";
import { useCopy, useLocale, type Language } from "#locale";
import duties from "../../../crew/contract/duties.json";
import { copy } from "./copy";
import type { Index } from "./model";
import { eligibleReviewers, refusal, reviewOf } from "./review";
import s from "./tracker.module.css";

/**
 * F91: the review of a development task in its card. Shows who reviews it and where it stands; the
 * owner puts it on review with an eligible reviewer (another model, not an assignee or the author).
 * Verdicts come from the reviewer's own turn, never from a button here.
 */
export default function ReviewPanel({
  item,
  index,
  directory,
  onAssign,
  onRun,
  onDecide,
  running = false,
  refusalPhrase,
}: {
  item: WorkItem;
  index: Index;
  directory: Directory;
  /** Absent when the viewer may not change the task. */
  onAssign?: (reviewerId: string) => void;
  /** Runs the assigned reviewer's turn (`AssignmentsProps.onReviewRun`); absent when the host gives none. */
  onRun?: () => void;
  /** The owner's answer on an approved result, when the one who decides is a person. */
  onDecide?: (value: "merge" | "keep", head: string) => void;
  /** A turn on this task is running. */
  running?: boolean;
  /** R6: the providers' words for why the server refused a reviewer's turn (`reviewRefusalPhrase`). */
  refusalPhrase?: (code: string, language: Language) => string | null | undefined;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const review = reviewOf(item);
  const reason = refusal(review?.refusal);
  const eligible = eligibleReviewers(item, directory);
  const [picked, choose] = useState<string>();
  // F95: in a project with an architecture reviewer they are the proposed one; the owner may choose another.
  const reviews = duties.find((duty) => duty.key === "architecture")?.skill ?? "";
  const architect = eligible.find((id) => {
    const member = directory.members.find((m) => m.id === id);
    return [...(member?.skills ?? []), ...(member?.customSkills ?? []).map((c) => c.id)].includes(reviews);
  });
  const chosen = picked ?? (review ? "" : (architect ?? ""));
  const name = (id: string) => index.people.get(id)?.name || id;
  // A team of one: nobody can check the work, so nothing is merged and the branch waits.
  const alone = directory.members.filter((m) => m.kind === "agent" && !m.excluded).length < 2;
  return (
    <section className={s.review} aria-label={t.review}>
      <h4>
        <SearchCheck aria-hidden />
        {t.review}
      </h4>
      {review ? (
        <>
          <p>
            {t.reviewer}: <b>{name(review.reviewerId)}</b> · <span>{t.reviewStatus[review.status]}</span>
          </p>
          {reason ? (
            <p role="status">{`${t.lastAttempt}: ${refusalPhrase?.(reason, language) || t.reviewRefused}`}</p>
          ) : (
            review.code && <p role="status">{t.reviewCode[review.code]}</p>
          )}
          {review.notes && <blockquote>{review.notes}</blockquote>}
          {review.status === "approved" && !review.packet && item.repository && <p role="status">{t.noPacket}</p>}
          {item.decision ? (
            <p role="status">
              {t.decided[item.decision.value]}
              {item.decision.value === "keep" && ` task-${item.id}`}
              {item.decision.notes && `: ${item.decision.notes}`}
            </p>
          ) : (
            onDecide &&
            review.status === "approved" &&
            review.packet &&
            review.version?.at === item.output?.at && (
              <div className={s.reviewAssign}>
                <Button type="button" onClick={() => onDecide("merge", review.packet!.commit)}>
                  {t.decideMerge}
                </Button>
                <Button type="button" variant="secondary" onClick={() => onDecide("keep", review.packet!.commit)}>
                  {t.decideKeep}
                </Button>
              </div>
            )
          )}
          {onRun && (review.status === "assigned" || review.status === "reviewing") && (
            <Button type="button" disabled={running} onClick={onRun}>
              {t.runReview}
            </Button>
          )}
        </>
      ) : (
        <p className={s.quiet}>{alone && item.output ? t.noSecondAgent : t.notReviewed}</p>
      )}
      {onAssign &&
        (eligible.length ? (
          <div className={s.reviewAssign}>
            <Select
              aria-label={t.reviewer}
              value={chosen}
              onChange={choose}
              options={[{ value: "", label: t.chooseReviewer }, ...eligible.map((id) => ({ value: id, label: name(id) }))]}
            />
            <Button type="button" disabled={!chosen} onClick={() => chosen && onAssign(chosen)}>
              {t.sendToReview}
            </Button>
          </div>
        ) : (
          <p className={s.quiet}>{t.noReviewer}</p>
        ))}
    </section>
  );
}
