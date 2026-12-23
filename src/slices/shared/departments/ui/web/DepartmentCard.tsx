import { useState } from "react";
import { Button, Select } from "#controls";
import type { Member } from "@contract";
import {
  addDepartmentOrder,
  completeDepartmentOrder,
  deleteDepartment,
  reassignDepartmentOrder,
  setWorkstationState,
  startDepartmentOrder,
  updateDepartment,
  type Department,
  type DepartmentOrder,
} from "./client";
import type { DepartmentsWords } from "./copy";
import { formatDepartmentEvent, resolveMemberLabel } from "./history";
import { RepositoriesSection } from "./RepositoriesSection";
import s from "./departments.module.css";

function orderStatusLabel(status: DepartmentOrder["status"], t: DepartmentsWords) {
  if (status === "running") return t.statusRunning;
  if (status === "waiting_reassignment") return t.statusWaiting;
  if (status === "done") return t.statusDone;
  if (status === "cancelled") return t.statusCancelled;
  return t.statusQueued;
}

type Props = {
  dept: Department;
  revision: number;
  owner: boolean;
  paused: boolean;
  busy: boolean;
  members: readonly Member[];
  allMembers?: readonly Member[];
  agents: readonly Member[];
  t: DepartmentsWords;
  run: (fn: (signal: AbortSignal) => Promise<void>) => Promise<void>;
  apply: (rev: number, updated: Department) => void;
  remove?: (rev: number, id: string) => void;
  onMoveMemberDepartment?: (memberId: string, department: string) => void;
};

export function DepartmentCard({
  dept,
  revision,
  owner,
  paused,
  busy,
  members,
  allMembers,
  agents,
  t,
  run,
  apply,
  remove,
  onMoveMemberDepartment,
}: Props) {
  const [title, setTitle] = useState("");
  const [conflictGroup, setConflictGroup] = useState("");
  const [movePick, setMovePick] = useState("");
  const [results, setResults] = useState<Record<string, string>>({});

  const lookup = allMembers ?? members;
  const memberName = (id?: string) => resolveMemberLabel(id, lookup, t);
  const hasRunning = dept.queue.some((o) => o.status === "running");
  const leadInactive = Boolean(dept.leadId && !members.some((m) => m.id === dept.leadId));
  const leadRecord = leadInactive ? lookup.find((m) => m.id === dept.leadId) : undefined;
  const inactiveLeadLabel = leadInactive
    ? `${resolveMemberLabel(dept.leadId, lookup, t)}${leadRecord?.excluded ? ` (${t.excluded})` : ""}`
    : "";
  const { canExecute, canAssign, allowExternal, scopes } = dept.permissions;

  return (
    <article className={s.card}>
      <div className={s.header}>
        <div>
          <strong>{dept.name}</strong>
          {dept.purpose && <p className={s.sub}>{dept.purpose}</p>}
        </div>
        <div className={s.meta}>
          <span className={s.badge}>
            {dept.resourceMode === "shared" ? t.resourceShared : t.resourceDedicated}
          </span>
          <span className={s.badge}>
            {dept.workstationState === "active" ? t.workstationActive : t.workstationLost}
          </span>
        </div>
      </div>

      <div className={s.meta} aria-label={t.permissions}>
        {canExecute && <span className={s.badge}>{t.canExecute}</span>}
        {canAssign && <span className={s.badge}>{t.canAssign}</span>}
        {allowExternal && <span className={s.badge}>{t.allowExternal}</span>}
        {!canExecute && !canAssign && !allowExternal && <span className={s.badge}>{t.readOnly}</span>}
        {scopes.length > 0 && (
          <span className={s.badge}>
            {t.scopes}: {scopes.join(", ")}
          </span>
        )}
      </div>

      <RepositoriesSection dept={dept} revision={revision} owner={owner} busy={busy} t={t} run={run} apply={apply} />

      {owner && (
        <div className={s.row}>
          <label className={s.field}>
            {t.lead}
            <Select
              aria-label={`${t.lead} · ${dept.name}`}
              value={dept.leadId ?? ""}
              disabled={busy}
              onChange={(next) => {
                const nextLead = next || null;
                void run(async (signal) => {
                  const res = await updateDepartment(dept.id, revision, { leadId: nextLead }, signal);
                  apply(res.revision, res.department);
                });
              }}
              options={[
                { value: "", label: t.unassigned },
                ...(leadInactive && dept.leadId ? [{ value: dept.leadId, label: inactiveLeadLabel, disabled: true }] : []),
                ...members.map((m) => ({ value: m.id, label: m.name || m.role })),
              ]}
            />
          </label>
          <Button
            type="button"
            disabled={busy}
            onClick={() =>
              void run(async (signal) => {
                const nextState = dept.workstationState === "active" ? "lost" : "active";
                const res = await setWorkstationState(dept.id, revision, nextState, signal);
                apply(res.revision, res.department);
              })
            }
          >
            {dept.workstationState === "active" ? t.markLost : t.restorePost}
          </Button>
          {remove && (
            <Button
              type="button"
              disabled={busy || hasRunning}
              onClick={() =>
                void run(async (signal) => {
                  const res = await deleteDepartment(dept.id, revision, signal);
                  remove(res.revision, dept.id);
                })
              }
            >
              {t.deleteDept}
            </Button>
          )}
        </div>
      )}

      {owner && onMoveMemberDepartment && agents.length > 0 && (
        <div className={s.row}>
          <label className={s.field}>
            {t.moveMember}
            <Select aria-label={t.moveMember} value={movePick} disabled={busy || paused} onChange={setMovePick}
              options={[{ value: "", label: t.unassigned }, ...agents.map((a) => ({ value: a.id, label: `${a.name} (${a.department || t.unassigned})` }))]} />
          </label>
          <Button
            type="button"
            disabled={busy || paused || !movePick}
            onClick={() => {
              if (!movePick) return;
              onMoveMemberDepartment(movePick, dept.name);
              setMovePick("");
            }}
          >
            {t.moveAction}
          </Button>
        </div>
      )}

      <div>
        <strong>{t.queue}</strong>
        {dept.queue.map((order) => (
          <div className={s.order} key={order.id}>
            <div className={s.orderInfo}>
              <strong>{order.title}</strong>
              <span className={s.sub}>
                {orderStatusLabel(order.status, t)} · {t.assignee}: {memberName(order.assigneeId)}
                {order.conflictGroup ? ` · ${order.conflictGroup}` : ""}
              </span>
            </div>
            {owner && (
              <div className={s.row}>
                {(order.status === "queued" || order.status === "waiting_reassignment") && (
                  <Button
                    type="button"
                    disabled={busy || paused || dept.workstationState === "lost" || !canExecute}
                    onClick={() =>
                      void run(async (signal) => {
                        const res = await startDepartmentOrder(dept.id, order.id, revision, undefined, signal);
                        apply(res.revision, res.department);
                      })
                    }
                  >
                    {t.start}
                  </Button>
                )}
                {order.status === "running" && (
                  <>
                    <input
                      aria-label={`${t.resultPlaceholder} · ${order.title}`}
                      placeholder={t.resultPlaceholder}
                      value={results[order.id] ?? ""}
                      disabled={busy}
                      maxLength={600}
                      onChange={(e) => setResults((prev) => ({ ...prev, [order.id]: e.target.value }))}
                    />
                    <Button
                      type="button"
                      disabled={busy}
                      onClick={() =>
                        void run(async (signal) => {
                          const text = (results[order.id] ?? "").trim() || "OK";
                          const res = await completeDepartmentOrder(dept.id, order.id, revision, text, signal);
                          setResults((prev) => {
                            const { [order.id]: _done, ...rest } = prev;
                            return rest;
                          });
                          apply(res.revision, res.department);
                        })
                      }
                    >
                      {t.complete}
                    </Button>
                  </>
                )}
                {order.status !== "done" && order.status !== "cancelled" && members.length > 0 && (
                  <Select
                    className={s.pick}
                    aria-label={`${t.reassign} · ${order.title}`}
                    value=""
                    disabled={busy || !canAssign}
                    onChange={(target) => {
                      if (!target) return;
                      void run(async (signal) => {
                        const res = await reassignDepartmentOrder(dept.id, order.id, revision, target, false, signal);
                        apply(res.revision, res.department);
                      });
                    }}
                    options={[{ value: "", label: `${t.reassign}…` }, ...members.map((m) => ({ value: m.id, label: m.name || m.role }))]}
                  />
                )}
              </div>
            )}
          </div>
        ))}
        {owner && (
          <div className={s.row}>
            <label className={s.field}>
              {t.orderTitle}
              <input value={title} onChange={(e) => setTitle(e.target.value)} />
            </label>
            <label className={s.field}>
              {t.conflictGroup}
              <input value={conflictGroup} onChange={(e) => setConflictGroup(e.target.value)} />
            </label>
            <Button
              type="button"
              disabled={busy || !title.trim()}
              onClick={() =>
                void run(async (signal) => {
                  const res = await addDepartmentOrder(
                    dept.id,
                    revision,
                    {
                      title: title.trim(),
                      ...(conflictGroup.trim() ? { conflictGroup: conflictGroup.trim() } : {}),
                    },
                    signal,
                  );
                  apply(res.revision, res.department);
                  setTitle("");
                  setConflictGroup("");
                })
              }
            >
              {t.addOrder}
            </Button>
          </div>
        )}
      </div>

      {dept.history.length > 0 && (
        <div>
          <strong>{t.history}</strong>
          <ul className={s.history}>
            {dept.history.slice(-6).map((ev) => (
              <li key={ev.id}>{formatDepartmentEvent(ev, lookup, t)}</li>
            ))}
          </ul>
        </div>
      )}
    </article>
  );
}
