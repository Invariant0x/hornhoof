import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Button, Notice, Select, useViewActions } from "#controls";
import { useCopy } from "#locale";
import type { Directory, Feature } from "@contract";
import {
  createDepartment,
  fetchDepartments,
  type Department,
  type DepartmentsState,
  type ResourceMode,
} from "./client";
import { copy } from "./copy";
import { DepartmentCard } from "./DepartmentCard";
import s from "./departments.module.css";

export type DepartmentsProps = Partial<Feature> & {
  directory?: Directory;
  owner?: boolean;
  paused?: boolean;
  onDepartmentsChange?: (names: string[]) => void;
  onMoveMemberDepartment?: (memberId: string, department: string) => void;
};

export default function DepartmentsView({
  directory,
  owner = true,
  paused = false,
  onDepartmentsChange,
  onMoveMemberDepartment,
}: DepartmentsProps) {
  const t = useCopy(copy);
  const [departments, setDepartments] = useState<Department[]>([]);

  const [name, setName] = useState("");
  const [purpose, setPurpose] = useState("");
  const [leadId, setLeadId] = useState("");
  const [resourceMode, setResourceMode] = useState<ResourceMode>("shared");
  const [canExecute, setCanExecute] = useState(true);
  const [canAssign, setCanAssign] = useState(true);
  const [allowExternal, setAllowExternal] = useState(false);
  const [firstOrderTitle, setFirstOrderTitle] = useState("");
  const [firstConflictGroup, setFirstConflictGroup] = useState("");

  const hydrated = useRef(false);
  const showDepartments = useCallback((state: DepartmentsState) => {
    hydrated.current = true;
    setDepartments(state.departments);
  }, []);
  const { calls, revision, setRevision, serverPaused, error, busy, runAction } = useViewActions(
    { fetch: fetchDepartments, show: showDepartments },
    t.failed,
  );

  const allMembers = directory?.members ?? [];
  const members = allMembers.filter((m) => !m.excluded);
  const agents = members.filter((m) => m.kind === "agent");
  const effectivePaused = paused || serverPaused;

  useEffect(() => {
    if (!hydrated.current) return;
    onDepartmentsChange?.(departments.map((d) => d.name));
  }, [departments, onDepartmentsChange]);

  const applyDepartment = useCallback((rev: number, updated: Department) => {
    if (!calls.live) return;
    hydrated.current = true;
    setRevision(rev);
    setDepartments((prev) =>
      prev.some((d) => d.id === updated.id)
        ? prev.map((d) => (d.id === updated.id ? updated : d))
        : [...prev, updated],
    );
  }, []);

  const removeDepartment = useCallback((rev: number, id: string) => {
    if (!calls.live) return;
    hydrated.current = true;
    setRevision(rev);
    setDepartments((prev) => prev.filter((d) => d.id !== id));
  }, []);

  async function handleCreate(e: FormEvent) {
    e.preventDefault();
    if (!name.trim()) return;
    await runAction(async (signal) => {
      const res = await createDepartment(
        revision,
        {
          name: name.trim(),
          purpose: purpose.trim(),
          ...(leadId ? { leadId } : {}),
          resourceMode,
          permissions: { canExecute, canAssign, allowExternal, scopes: [] },
          ...(firstOrderTitle.trim()
            ? {
                firstOrder: {
                  title: firstOrderTitle.trim(),
                  ...(firstConflictGroup.trim() ? { conflictGroup: firstConflictGroup.trim() } : {}),
                },
              }
            : {}),
        },
        signal,
      );
      applyDepartment(res.revision, res.department);
      if (calls.live) {
        setName("");
        setPurpose("");
        setFirstOrderTitle("");
        setFirstConflictGroup("");
      }
    });
  }

  return (
    <section className={s.root} aria-label={t.title}>
      <div className={s.header}>
        <div>
          <h3>{t.title}</h3>
        </div>
      </div>

      <Notice error>{error}</Notice>

      {owner && (
        <form className={s.form} onSubmit={(e) => void handleCreate(e)}>
          <strong>{t.create}</strong>
          <div className={s.grid}>
            <label className={s.field}>
              {t.name}
              <input value={name} onChange={(e) => setName(e.target.value)} required maxLength={80} />
            </label>
            <label className={s.field}>
              {t.purpose}
              <input value={purpose} onChange={(e) => setPurpose(e.target.value)} maxLength={400} />
            </label>
            <label className={s.field}>
              {t.lead}
              <Select aria-label={t.lead} value={leadId} onChange={setLeadId}
                options={[{ value: "", label: t.unassigned }, ...members.map((m) => ({ value: m.id, label: m.name || m.role }))]} />
            </label>
            <label className={s.field}>
              {t.resourceMode}
              <Select aria-label={t.resourceMode} value={resourceMode} onChange={(mode) => setResourceMode(mode as ResourceMode)}
                options={[{ value: "shared", label: t.resourceShared }, { value: "dedicated", label: t.resourceDedicated }]} />
            </label>
            <label className={s.field}>
              {t.firstOrder}
              <input value={firstOrderTitle} onChange={(e) => setFirstOrderTitle(e.target.value)} maxLength={120} />
            </label>
            <label className={s.field}>
              {t.conflictGroup}
              <input value={firstConflictGroup} onChange={(e) => setFirstConflictGroup(e.target.value)} maxLength={64} />
            </label>
          </div>
          <div className={s.checks}>
            <label>
              <input type="checkbox" checked={canExecute} onChange={(e) => setCanExecute(e.target.checked)} />
              {t.canExecute}
            </label>
            <label>
              <input type="checkbox" checked={canAssign} onChange={(e) => setCanAssign(e.target.checked)} />
              {t.canAssign}
            </label>
            <label>
              <input type="checkbox" checked={allowExternal} onChange={(e) => setAllowExternal(e.target.checked)} />
              {t.allowExternal}
            </label>
          </div>
          <div className={s.row}>
            <Button type="submit" variant="primary" disabled={busy || !name.trim()}>
              {t.save}
            </Button>
          </div>
        </form>
      )}

      {!departments.length && <p className={s.sub}>{t.empty}</p>}

      {departments.map((dept) => (
        <DepartmentCard
          key={dept.id}
          dept={dept}
          revision={revision}
          owner={owner}
          paused={effectivePaused}
          busy={busy}
          members={members}
          allMembers={allMembers}
          agents={agents}
          t={t}
          run={runAction}
          apply={applyDepartment}
          remove={removeDepartment}
          onMoveMemberDepartment={onMoveMemberDepartment}
        />
      ))}
    </section>
  );
}
