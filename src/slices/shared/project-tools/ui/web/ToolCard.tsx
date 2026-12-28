import { useState } from "react";
import { say } from "#api";
import { Button } from "#controls";
import { useLocale } from "#locale";
import { press, type ToolActions } from "./actions";
import {
  compareToolVersions,
  deleteProjectTool,
  disableProjectTool,
  fetchVersionSource,
  proposeToolVersion,
  type ProposeVersionPayload,
  type ToolVersion,
  type VersionDiff,
} from "./client";
import { formatPermissions, kindLabel } from "./labels";
import { VersionRow } from "./VersionRow";
import s from "./projectTools.module.css";

/** What "New version" proposes after `latest`: its code once more. */
async function nextVersion(
  toolId: string,
  latest: ToolVersion,
  signal: AbortSignal,
): Promise<ProposeVersionPayload> {
  return {
    initiator: "captain",
    purpose: latest.purpose,
    inputs: latest.inputs,
    permissions: latest.permissions,
    verificationHint: latest.verificationHint,
    source: (await fetchVersionSource(toolId, latest.version, signal)).source,
  };
}

/** The last events of a tool; the server's sentences are said in the screen's language. */
function History({ tool, t }: Pick<ToolActions, "tool" | "t">) {
  const { language } = useLocale();
  return (
    <div>
      <strong>{t.history}</strong>
      <ul className={s.history}>
        {tool.history.slice(-6).map((ev) => (
          <li key={ev.id}>{say(ev.detail, language)}</li>
        ))}
      </ul>
    </div>
  );
}

/** A tool of the former built-in previews: nothing runs it any more, it is only deleted. */
function FormerTool({ tool, revision, owner, paused, busy, t, run, changed }: ToolActions) {
  return (
    <article className={s.card}>
      <div className={s.header}>
        <h3>{tool.name}</h3>
        {owner && (
          <Button
            type="button"
            disabled={busy || paused}
            onClick={press(run, changed, (signal) => deleteProjectTool(tool.id, revision, signal))}
          >
            {t.deleteBtn}
          </Button>
        )}
      </div>
    </article>
  );
}

export function ToolCard(actions: ToolActions) {
  return actions.tool.versions.some((ver) => ver.sourceFile) ? <ModuleCard {...actions} /> : <FormerTool {...actions} />;
}

function ModuleCard(actions: ToolActions) {
  const { tool, revision, owner, paused, busy, t, run, changed } = actions;
  const [diff, setDiff] = useState<VersionDiff>();
  const latest = tool.versions[tool.versions.length - 1];

  const changedAnew = () => {
    setDiff(undefined);
    changed();
  };

  return (
    <article className={s.card}>
      <div className={s.header}>
        <div>
          <h3>{tool.name}</h3>
          <p className={s.sub}>
            {kindLabel(tool.kind, t)} · {t.permissions}:{" "}
            {formatPermissions(
              tool.grantedPermissions,
              t,
              Boolean(tool.versions.find((v) => v.version === tool.activeVersion)?.sourceFile),
            )}
          </p>
        </div>
        <div className={s.row}>
          <span className={s.badge} data-active={!!tool.activeVersion}>
            {tool.activeVersion ? `${t.activeBadge} · v${tool.activeVersion}` : t.inactiveBadge}
          </span>
          {owner && tool.activeVersion && (
            <Button
              type="button"
              disabled={busy}
              onClick={press(run, changedAnew, (signal) =>
                disableProjectTool(tool.id, revision, signal),
              )}
            >
              {t.disableBtn}
            </Button>
          )}
          {owner && latest && (
            <Button
              type="button"
              disabled={busy || paused}
              onClick={press(run, changedAnew, async (signal) =>
                proposeToolVersion(tool.id, revision, await nextVersion(tool.id, latest, signal), signal),
              )}
            >
              {t.newVersionBtn}
            </Button>
          )}
          {tool.versions.length >= 2 && (
            <Button
              type="button"
              disabled={busy}
              onClick={() => {
                const prev = tool.versions[tool.versions.length - 2]!;
                void run((signal) => compareToolVersions(tool.id, prev.version, latest!.version, signal)).then(
                  (found) => found && setDiff(found),
                );
              }}
            >
              {t.compareBtn}
            </Button>
          )}
        </div>
      </div>

      {diff && (
        <div className={s.diff}>
          <strong>
            {t.diffTitle}: v{diff.fromVersion} → v{diff.toVersion}
          </strong>
          {(diff.fromSourceSha256 || diff.toSourceSha256) && (
            <span>
              {diff.sourceChanged ? t.sourceChanged : t.sourceUnchanged}
              {` (${diff.fromSourceBytes ?? 0} ${t.bytesLabel} → ${diff.toSourceBytes ?? 0} ${t.bytesLabel})`}
            </span>
          )}
          <span>
            {t.addedPerms}: {formatPermissions(diff.addedPermissions, t)}
          </span>
          <span>
            {t.removedPerms}: {formatPermissions(diff.removedPermissions, t)}
          </span>
        </div>
      )}

      {tool.versions.map((ver) => (
        <VersionRow key={ver.version} {...actions} ver={ver} changedAnew={changedAnew} />
      ))}

      {tool.history.length > 0 && <History tool={tool} t={t} />}
    </article>
  );
}
