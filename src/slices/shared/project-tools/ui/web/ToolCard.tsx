import { useState } from "react";
import { say } from "#api";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import { fetchSource, turnOff, turnOn, type Tool } from "./client";
import { copy } from "./copy";
import s from "./projectTools.module.css";

type Props = {
  tool: Tool;
  owner: boolean;
  paused: boolean;
  busy: boolean;
  run: (action: (signal: AbortSignal) => Promise<unknown>) => Promise<unknown>;
};

/** One module: what it gave, its versions with their code; the captain turns it off or a version on. */
export function ToolCard({ tool, owner, paused, busy, run }: Props) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const [code, setCode] = useState<{ version: number; source: string }>();

  async function toggle(version: number) {
    if (code?.version === version) return setCode(undefined);
    const got = await run((signal) => fetchSource(tool.id, version, signal).then(({ source }) => setCode({ version, source })));
    if (got === null) setCode(undefined);
  }

  return (
    <article className={s.card}>
      <div className={s.header}>
        <h3>{tool.name}</h3>
        <div className={s.row}>
          <span className={s.badge} data-active={!!tool.activeVersion}>
            {tool.activeVersion ? `${t.isOn} · v${tool.activeVersion}` : t.isOff}
          </span>
          {owner && tool.activeVersion && (
            <Button type="button" disabled={busy} onClick={() => void run((signal) => turnOff(tool.id, signal))}>
              {t.off}
            </Button>
          )}
        </div>
      </div>

      {tool.activeVersion && tool.lastRunError && <Notice error>{say(tool.lastRunError, language)}</Notice>}
      {tool.activeVersion && tool.lastGoodResult && (
        <div className={s.result}>
          <strong>{tool.lastGoodResult.summary}</strong>
          <ul>
            {tool.lastGoodResult.rows.map((row, i) => (
              <li key={i}>
                {row.label}: {row.value}
              </li>
            ))}
          </ul>
        </div>
      )}

      {[...tool.versions].reverse().map(({ version, createdAt }) => (
        <div key={version} className={s.version}>
          <div className={s.header}>
            <span>
              v{version} · {new Date(createdAt).toLocaleString(language, { dateStyle: "short", timeStyle: "short" })}
            </span>
            <div className={s.row}>
              {owner && version !== tool.activeVersion && (
                <Button type="button" disabled={busy || paused} onClick={() => void run((signal) => turnOn(tool.id, version, signal))}>
                  {t.on}
                </Button>
              )}
              <Button type="button" aria-expanded={code?.version === version} onClick={() => void toggle(version)}>
                {t.code}
              </Button>
            </div>
          </div>
          {code?.version === version && <pre className={s.code}>{code.source}</pre>}
        </div>
      ))}
    </article>
  );
}
