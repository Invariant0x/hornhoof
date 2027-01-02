import { Badge } from "#controls";
import type { Language } from "#locale";
import type { MemoryEntry, PersonBiography, PersonProgress, XpAward } from "../../contract/life";
import { say, shipClock, word, type Names } from "./labels";
import styles from "./routines.module.css";

function memoryText(entry: MemoryEntry, language: Language, names: Names): string {
  const people = (entry.with ?? []).map((id) => names.person(id)).join(", ");
  return say(language, entry.key, {
    title: entry.title ?? entry.goal ?? "",
    goal: entry.goal ?? "",
    with: people,
    level: entry.level ?? 1,
  });
}

function isSubgoalAward(award: XpAward): boolean {
  return award.reason === "subgoal_completed" || award.difficulty === "milestone";
}

function awardSummary(award: XpAward, language: Language): string {
  const what = award.taskTitle ?? award.goalTitle ?? award.taskId ?? award.goalId ?? "";
  const diff =
    award.difficultyLevel !== undefined
      ? say(language, "difficultyLevel", { n: award.difficultyLevel })
      : word(language, "difficulty", award.difficulty);
  const role = word(language, "reason", award.reason);
  const tail = award.capped ? ` · ${say(language, "cappedNote")}` : "";
  const head = what ? `${what} · ` : "";
  const kindText = isSubgoalAward(award) ? role : `${diff} · ${role}`;
  return `+${award.xp} XP · ${head}${kindText}${tail}`;
}

export function BiographySection({ bio, language, names }: { bio?: PersonBiography; language: Language; names: Names }) {
  if (!bio || !bio.origin) return null;
  const recent = [...bio.memory].reverse();
  return (
    <section className={styles.profile} aria-label={say(language, "biography")}>
      <h3>{say(language, "biography")}</h3>
      <dl>
        <div>
          <dt>{say(language, "temperament")}</dt>
          <dd>{word(language, "temperament", bio.temperament)}</dd>
        </div>
        <div>
          <dt>{say(language, "origin")}</dt>
          <dd>{word(language, "origin", bio.origin)}</dd>
        </div>
        <div>
          <dt>{say(language, "personalGoal")}</dt>
          <dd>{word(language, "motivation", bio.motivation)}</dd>
        </div>
        <div>
          <dt>{say(language, "style")}</dt>
          <dd>{word(language, "style", bio.wardrobeStyle)}</dd>
        </div>
      </dl>
      <h4>{say(language, "personalMemory")}</h4>
      {recent.length === 0 ? (
        <p className={styles.muted}>{say(language, "noMemory")}</p>
      ) : (
        <ul className={styles.memoryList}>
          {recent.slice(0, 8).map((m) => (
            <li key={m.id}>
              <time>{shipClock(m.at)}</time> {memoryText(m, language, names)}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

export function ProgressSection({ progress, language, names }: { progress?: PersonProgress; language: Language; names: Names }) {
  if (!progress) return null;
  const isMax = progress.nextLevelXp === undefined;
  const span = progress.nextLevelXp !== undefined ? Math.max(1, progress.nextLevelXp - progress.levelFloorXp) : 1;
  const pct = Math.round(Math.max(0, Math.min(100, (progress.xpInLevel / span) * 100)));
  const last = progress.history.at(-1);
  return (
    <section className={styles.profile} aria-label={say(language, "development")}>
      <div className={styles.profileHead}>
        <h3>{say(language, "development")}</h3>
        <Badge>{say(language, "level", { n: progress.level })}</Badge>
        <span className={styles.muted}>{say(language, "tier", { n: progress.tier })}</span>
      </div>
      <p className={styles.muted}>
        {say(language, "acceptedTasks", { n: progress.acceptedTasks })} ·{" "}
        {isMax
          ? `${say(language, "xpTotal", { xp: progress.xp })} · ${say(language, "maxLevel")}`
          : say(language, "xpProgress", { xp: progress.xp, toNext: progress.xpToNext ?? 0 })}
      </p>
      {!isMax && (
        <div
          className={styles.progressBar}
          role="progressbar"
          aria-label={say(language, "development")}
          aria-valuemin={progress.levelFloorXp}
          aria-valuemax={progress.nextLevelXp}
          aria-valuenow={progress.xp}
        >
          <b style={{ width: `${pct}%` }} />
        </div>
      )}
      {last && (
        <p className={styles.muted}>
          {say(language, "lastContribution")}: {awardSummary(last, language)}
        </p>
      )}
      {progress.history.length === 0 ? (
        <p className={styles.muted}>{say(language, "noAwards")}</p>
      ) : (
        <details className={styles.awardDetails}>
          <summary>{say(language, "awardHistory", { n: progress.history.length })}</summary>
          <ul>
            {[...progress.history].reverse().map((a) => (
              <li key={`${a.id}-${a.at}`}>
                <span>{awardSummary(a, language)}</span>
                <span className={styles.muted}>
                  {say(language, "participants", { n: a.participants.map((id) => names.person(id)).join(", ") })}
                  {a.goalTitle && !isSubgoalAward(a) ? ` · ${a.goalTitle}` : ""}
                </span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}
