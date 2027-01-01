import { errorText, useResource } from "#api";
import { Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import { fetchTools } from "./client";
import { copy } from "./copy";
import { ToolCard } from "./ToolCard";
import s from "./projectTools.module.css";

export type ProjectToolsProps = Partial<Feature> & { owner?: boolean; paused?: boolean };

export default function ProjectToolsView({ owner = true, paused = false }: ProjectToolsProps) {
  const t = useCopy(copy);
  const { data, error, busy, run } = useResource(fetchTools);
  const tools = data?.tools ?? [];

  return (
    <section className={s.root} aria-label={t.title}>
      <div>
        <h2>{t.title}</h2>
        <p className={s.sub}>{t.subtitle}</p>
      </div>
      <Notice error>{error ? errorText(error, {}, t.failed) : null}</Notice>
      {!tools.length && <p className={s.sub}>{t.empty}</p>}
      {tools.map((tool) => (
        <ToolCard key={tool.id} tool={tool} owner={owner} paused={paused || !!data?.paused} busy={busy} run={run} />
      ))}
    </section>
  );
}
