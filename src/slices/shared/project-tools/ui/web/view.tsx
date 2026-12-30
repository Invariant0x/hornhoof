import { errorText, say, useResource } from "#api";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { Feature } from "@contract";
import { press } from "./actions";
import {
  fetchProjectTools,
  runActiveProjectTool,
  type SandboxSnapshot,
} from "./client";
import { copy } from "./copy";
import { ToolCard } from "./ToolCard";
import { TrialSummary } from "./TrialSummary";
import s from "./projectTools.module.css";

export type ProjectToolsProps = Partial<Feature> & {
  snapshot?: SandboxSnapshot;
  owner?: boolean;
  paused?: boolean;
  refreshKey?: number;
  onMutated?: () => void;
};

export default function ProjectToolsView({
  snapshot,
  owner = true,
  paused = false,
  refreshKey,
  onMutated,
}: ProjectToolsProps) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const { data, error, busy, run } = useResource(fetchProjectTools, refreshKey);
  const { tools, revision, paused: serverPaused } = data ?? { tools: [], revision: 0 };
  const effectivePaused = paused || Boolean(serverPaused);
  const changed = () => onMutated?.();

  const activeSnapshot: SandboxSnapshot = snapshot ?? {
    goalTitle: "",
    subgoals: [],
    tasks: [],
  };
  const activeTools = tools.flatMap((tool) => {
    const activeVer = tool.versions.find((v) => v.version === tool.activeVersion);
    return activeVer?.sourceFile ? [{ tool, activeVer }] : [];
  });

  return (
    <section className={s.root} aria-label={t.title}>
      <div className={s.header}>
        <div>
          <h2>{t.title}</h2>
          <p className={s.sub}>{t.subtitle}</p>
        </div>
      </div>

      <Notice error>{error ? errorText(error, {}, t.failed) : null}</Notice>

      {activeTools.length > 0 && (
        <section className={s.live} aria-label={t.liveModules}>
          <strong>{t.liveModules}</strong>
          {activeTools.map(({ tool, activeVer }) => {
            const shownResult = tool.lastGoodResult ?? activeVer.lastTrial;
            return (
              <article className={s.card} key={`live-${tool.id}`}>
                <div className={s.header}>
                  <div>
                    <h3>
                      {tool.name} · v{tool.activeVersion}
                    </h3>
                    <p className={s.sub}>{activeVer.purpose}</p>
                  </div>
                  {owner && (
                    <Button
                      type="button"
                      disabled={busy || effectivePaused}
                      onClick={press(run, changed, (signal) =>
                        runActiveProjectTool(tool.id, revision, activeSnapshot, signal),
                      )}
                    >
                      {t.refreshBtn}
                    </Button>
                  )}
                </div>
                {tool.lastRunError && (
                  <Notice error>
                    {t.runErrorLabel}: {say(tool.lastRunError, language)}
                  </Notice>
                )}
                {shownResult ? (
                  <div>
                    <p className={s.sub}>{t.lastGoodLabel}</p>
                    <TrialSummary trial={shownResult} t={t} withSources />
                  </div>
                ) : (
                  <p className={s.sub}>{t.noResultYet}</p>
                )}
              </article>
            );
          })}
        </section>
      )}

      {!tools.length && <p className={s.sub}>{t.empty}</p>}

      {tools.map((tool) => (
        <ToolCard
          key={tool.id}
          tool={tool}
          revision={revision}
          owner={owner}
          paused={effectivePaused}
          busy={busy}
          snapshot={activeSnapshot}
          t={t}
          run={run}
          changed={changed}
        />
      ))}

    </section>
  );
}
