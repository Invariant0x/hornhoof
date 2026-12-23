import type { TrialReport } from "./client";
import type { ProjectToolsWords } from "./copy";
import { formatSources } from "./labels";
import { formatModuleOutput } from "./result";
import s from "./projectTools.module.css";

/** What one sandbox trial or run of a module gave; `withSources` adds the line of data it used and was refused. */
export function TrialSummary({
  trial,
  t,
  withSources = false,
}: {
  trial: TrialReport;
  t: ProjectToolsWords;
  withSources?: boolean;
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
      {withSources && (
        <p className={s.sub}>
          {t.usedSources}: {formatSources(formatted.usedSources, t)}
          {hasBlocked && ` · ${t.blockedSources}: ${formatSources(formatted.blockedSources, t)}`}
        </p>
      )}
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
