import { say } from "#api";
import { useLocale } from "#locale";
import type { TrialReport } from "./client";
import type { ProjectToolsWords } from "./copy";
import { formatSources } from "./labels";
import { formatModuleOutput } from "./result";
import s from "./projectTools.module.css";

/** What one sandbox trial or run of a module gave; `withSources` adds the line of data it used. */
export function TrialSummary({
  trial,
  t,
  withSources = false,
}: {
  trial: TrialReport;
  t: ProjectToolsWords;
  withSources?: boolean;
}) {
  const { language } = useLocale();
  const formatted = formatModuleOutput(trial);
  const heading = say(formatted.summary, language) || (formatted.passed ? t.jsonResultSummary : t.trialCodeError);
  return (
    <div className={s.trial}>
      <strong>{heading}</strong>
      {!formatted.passed && (
        <p className={s.sub}>
          {t.trialCodeError}. {t.trialFixInChatHint}
        </p>
      )}
      {withSources && (
        <p className={s.sub}>
          {t.usedSources}: {formatSources(formatted.usedSources, t)}
        </p>
      )}
      {formatted.rows.length > 0 && (
        <ul>
          {formatted.rows.map((r, idx) => (
            <li key={idx}>
              {say(r.label, language)}: {say(r.value, language)}
            </li>
          ))}
        </ul>
      )}
      {formatted.rawJson && <pre className={s.code}>{formatted.rawJson}</pre>}
      {formatted.truncated && <p className={s.sub}>{t.truncatedNote}</p>}
    </div>
  );
}
