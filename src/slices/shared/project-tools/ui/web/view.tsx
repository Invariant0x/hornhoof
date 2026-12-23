import { useCallback, useState } from "react";
import { Button, Notice, useViewActions } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import {
  fetchProjectTools,
  runActiveProjectTool,
  type ProjectTool,
  type ProjectToolsState,
  type SandboxSnapshot,
} from "./client";
import { copy } from "./copy";
import { ToolCard, TrialSummary } from "./ToolCard";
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
  const [tools, setTools] = useState<ProjectTool[]>([]);

  const showTools = useCallback((state: ProjectToolsState) => setTools(state.tools), []);
  // A new `refreshKey` closes the view's calls and reads its state again.
  const { calls, revision, setRevision, serverPaused, error, busy, runAction } = useViewActions(
    { fetch: fetchProjectTools, show: showTools },
    t.failed,
    refreshKey,
  );
  const effectivePaused = paused || serverPaused;

  const applyTool = useCallback(
    (rev: number, updated: ProjectTool) => {
      if (!calls.live) return;
      setRevision(rev);
      setTools((prev) =>
        prev.some((x) => x.id === updated.id)
          ? prev.map((x) => (x.id === updated.id ? updated : x))
          : [...prev, updated],
      );
      onMutated?.();
    },
    [onMutated],
  );

  const activeSnapshot: SandboxSnapshot = snapshot ?? {
    goalTitle: "",
    subgoals: [],
    tasks: [],
  };
  const activeTools = tools.filter((tool) => !!tool.activeVersion);

  return (
    <section className={s.root} aria-label={t.title}>
      <div className={s.header}>
        <div>
          <h2>{t.title}</h2>
          <p className={s.sub}>{t.subtitle}</p>
        </div>
      </div>

      <Notice error>{error}</Notice>

      {activeTools.length > 0 && (
        <section className={s.live} aria-label={t.liveModules}>
          <strong>{t.liveModules}</strong>
          {activeTools.map((tool) => {
            const activeVer = tool.versions.find((v) => v.version === tool.activeVersion);
            const shownResult = tool.lastGoodResult ?? activeVer?.lastTrial;
            return (
              <article className={s.card} key={`live-${tool.id}`}>
                <div className={s.header}>
                  <div>
                    <h3>
                      {tool.name} · v{tool.activeVersion}
                    </h3>
                    {activeVer && <p className={s.sub}>{activeVer.purpose}</p>}
                  </div>
                  {owner && (
                    <Button
                      type="button"
                      disabled={busy || effectivePaused}
                      onClick={() =>
                        void runAction(async (signal) => {
                          const res = await runActiveProjectTool(
                            tool.id,
                            revision,
                            activeSnapshot,
                            signal,
                          );
                          applyTool(res.revision, res.tool);
                        })
                      }
                    >
                      {t.refreshBtn}
                    </Button>
                  )}
                </div>
                {tool.lastRunError && (
                  <Notice error>
                    {t.runErrorLabel}: {tool.lastRunError}
                  </Notice>
                )}
                {shownResult ? (
                  <div>
                    <p className={s.sub}>{t.lastGoodLabel}</p>
                    <TrialSummary trial={shownResult} t={t} />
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
          run={runAction}
          apply={applyTool}
        />
      ))}

    </section>
  );
}
