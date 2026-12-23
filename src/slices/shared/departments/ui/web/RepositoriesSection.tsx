import { useState } from "react";
import { Button } from "#controls";
import { parseCheck } from "./check";
import {
  addDepartmentRepository,
  removeDepartmentRepository,
  updateDepartmentRepository,
  type Department,
  type DepartmentRepository,
} from "./client";
import type { DepartmentsWords } from "./copy";
import s from "./departments.module.css";

type Props = {
  dept: Department;
  revision: number;
  owner: boolean;
  busy: boolean;
  t: DepartmentsWords;
  run: (fn: (signal: AbortSignal) => Promise<void>) => Promise<void>;
  apply: (rev: number, updated: Department) => void;
};

/** F55→F07: the repositories tasks of a department may be given. Members read; the owner adds, renames the base branch and removes. */
export function RepositoriesSection({ dept, revision, owner, busy, t, run, apply }: Props) {
  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [branch, setBranch] = useState("");
  const [branches, setBranches] = useState<Record<string, string>>({});
  const repositories = dept.repositories ?? [];

  return (
    <section className={s.section} aria-label={`${t.repositories} · ${dept.name}`}>
      <strong>{t.repositories}</strong>
      <p className={s.sub}>{t.repositoriesHint}</p>
      {repositories.length === 0 && <p className={s.sub}>{t.repositoriesEmpty}</p>}
      <div className={s.list} role="list">
        {repositories.map((repo) => (
          <div key={repo.id} className={s.row} role="listitem">
            <span>
              <strong>{repo.name}</strong> <code>{repo.url}</code> · {t.repoBranch}: <code>{repo.branch}</code> · ./{repo.folder}
            </span>
            <RepositoryCheck dept={dept} repo={repo} revision={revision} owner={owner} busy={busy} t={t} run={run} apply={apply} />
            {owner && (
              <>
                <input
                  aria-label={`${t.repoBranch} · ${repo.name}`}
                  value={branches[repo.id] ?? repo.branch}
                  disabled={busy}
                  onChange={(e) => setBranches({ ...branches, [repo.id]: e.target.value })}
                />
                <Button
                  type="button"
                  disabled={busy || !(branches[repo.id] ?? "").trim() || branches[repo.id] === repo.branch}
                  onClick={() =>
                    void run(async (signal) => {
                      const res = await updateDepartmentRepository(
                        dept.id, repo.id, revision, { branch: (branches[repo.id] ?? "").trim() }, signal,
                      );
                      apply(res.revision, res.department);
                    })
                  }
                >
                  {t.saveBranch}
                </Button>
                <Button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void run(async (signal) => {
                      const res = await removeDepartmentRepository(dept.id, repo.id, revision, signal);
                      apply(res.revision, res.department);
                    })
                  }
                >
                  {t.removeRepository}
                </Button>
              </>
            )}
          </div>
        ))}
      </div>
      {owner && (
        <form
          className={s.row}
          onSubmit={(e) => {
            e.preventDefault();
            const address = url.trim();
            if (!address) return;
            void run(async (signal) => {
              const res = await addDepartmentRepository(
                dept.id,
                revision,
                {
                  url: address,
                  ...(name.trim() ? { name: name.trim() } : {}),
                  ...(branch.trim() ? { branch: branch.trim() } : {}),
                },
                signal,
              );
              apply(res.revision, res.department);
              setUrl("");
              setName("");
              setBranch("");
            });
          }}
        >
          <input
            aria-label={t.repoUrl}
            placeholder="https://"
            inputMode="url"
            autoComplete="off"
            value={url}
            disabled={busy}
            onChange={(e) => setUrl(e.target.value)}
          />
          <input aria-label={t.repoName} placeholder={t.repoName} value={name} disabled={busy} onChange={(e) => setName(e.target.value)} />
          <input aria-label={t.repoBranch} placeholder="main" value={branch} disabled={busy} onChange={(e) => setBranch(e.target.value)} />
          <Button type="submit" disabled={busy || !url.trim().startsWith("https://")}>
            {t.addRepository}
          </Button>
        </form>
      )}
    </section>
  );
}

type CheckProps = Props & { repo: DepartmentRepository };

/** F07: how the project of one repository is checked: everyone reads it, the owner sets it whole or takes it off. */
function RepositoryCheck({ dept, repo, revision, owner, busy, t, run, apply }: CheckProps) {
  const set = repo.checkImage !== undefined && repo.checkCommand !== undefined && repo.checkTimeoutSec !== undefined;
  const [image, setImage] = useState(repo.checkImage ?? "");
  const [command, setCommand] = useState((repo.checkCommand ?? []).join("\n"));
  const [timeout, setTimeoutText] = useState(repo.checkTimeoutSec === undefined ? "" : String(repo.checkTimeoutSec));
  const parsed = parseCheck(image, command, timeout);
  const save = (patch: Parameters<typeof updateDepartmentRepository>[3]) =>
    void run(async (signal) => {
      const res = await updateDepartmentRepository(dept.id, repo.id, revision, patch, signal);
      apply(res.revision, res.department);
    });
  return (
    <div className={s.section} aria-label={`${t.checkTitle} · ${repo.name}`}>
      <strong>{t.checkTitle}</strong>
      <p className={s.sub}>
        {set
          ? t.checkSet.replace("{image}", repo.checkImage ?? "").replace("{seconds}", String(repo.checkTimeoutSec ?? ""))
          : t.checkNone}
      </p>
      {owner && (
        <>
          <input
            aria-label={`${t.checkImage} · ${repo.name}`}
            placeholder="sha256:…"
            autoComplete="off"
            value={image}
            disabled={busy}
            onChange={(e) => setImage(e.target.value)}
          />
          <textarea
            aria-label={`${t.checkCommand} · ${repo.name}`}
            rows={3}
            value={command}
            disabled={busy}
            onChange={(e) => setCommand(e.target.value)}
          />
          <input
            aria-label={`${t.checkTimeout} · ${repo.name}`}
            inputMode="numeric"
            value={timeout}
            disabled={busy}
            onChange={(e) => setTimeoutText(e.target.value)}
          />
          <Button
            type="button"
            disabled={busy || !parsed}
            onClick={() =>
              parsed && save({ checkImage: parsed.image, checkCommand: parsed.command, checkTimeoutSec: parsed.timeoutSec })
            }
          >
            {t.saveCheck}
          </Button>
          {set && (
            <Button
              type="button"
              disabled={busy}
              onClick={() => save({ checkImage: null, checkCommand: null, checkTimeoutSec: null })}
            >
              {t.clearCheck}
            </Button>
          )}
        </>
      )}
    </div>
  );
}
