import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import {
  createProjectTool,
  fetchProjectTools,
  type Initiator,
  type ProjectTool,
  type SandboxMetric,
  type SandboxSnapshot,
  type ToolKind,
} from "./client";
import { copy } from "./copy";
import { ToolCard } from "./ToolCard";
import s from "./projectTools.module.css";

export type ProjectToolsProps = Partial<Feature> & {
  snapshot?: SandboxSnapshot;
  owner?: boolean;
  paused?: boolean;
};

const SOURCE_OPTIONS = ["goals", "subgoals", "tasks", "results"] as const;
const PERM_OPTIONS = [
  "read:goals",
  "read:subgoals",
  "read:tasks",
  "read:results",
  "render:summary",
  "export:local-report",
] as const;

function toggleItem(list: string[], item: string): string[] {
  return list.includes(item) ? list.filter((x) => x !== item) : [...list, item];
}

export default function ProjectToolsView({
  snapshot,
  owner = true,
  paused = false,
}: ProjectToolsProps) {
  const t = useCopy(copy);
  const [revision, setRevision] = useState(0);
  const [serverPaused, setServerPaused] = useState(false);
  const [tools, setTools] = useState<ProjectTool[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const [name, setName] = useState("");
  const [kind, setKind] = useState<ToolKind>("tool");
  const [initiator, setInitiator] = useState<Initiator>("captain");
  const [purpose, setPurpose] = useState("");
  const [verificationHint, setVerificationHint] = useState("");
  const [metric, setMetric] = useState<SandboxMetric>("completion_rate");
  const [inputs, setInputs] = useState<string[]>(["goals", "tasks"]);
  const [permissions, setPermissions] = useState<string[]>([
    "read:goals",
    "read:tasks",
    "render:summary",
  ]);

  const mounted = useRef(true);
  const actionCtrl = useRef<AbortController | null>(null);
  const effectivePaused = paused || serverPaused;

  const load = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const state = await fetchProjectTools(signal);
        if (!mounted.current || signal?.aborted) return;
        setRevision(state.revision);
        setServerPaused(Boolean(state.paused));
        setTools(state.tools);
      } catch (err) {
        if (mounted.current && !signal?.aborted) {
          setError(err instanceof Error ? err.message : t.failed);
        }
      }
    },
    [t.failed],
  );

  useEffect(() => {
    mounted.current = true;
    const ctrl = new AbortController();
    void load(ctrl.signal);
    return () => {
      mounted.current = false;
      ctrl.abort();
      actionCtrl.current?.abort();
      actionCtrl.current = null;
    };
  }, [load]);

  const applyTool = useCallback((rev: number, updated: ProjectTool) => {
    if (!mounted.current) return;
    setRevision(rev);
    setTools((prev) =>
      prev.some((x) => x.id === updated.id)
        ? prev.map((x) => (x.id === updated.id ? updated : x))
        : [...prev, updated],
    );
  }, []);

  const runAction = useCallback(
    async (fn: (signal: AbortSignal) => Promise<void>) => {
      actionCtrl.current?.abort();
      const ctrl = new AbortController();
      actionCtrl.current = ctrl;
      setBusy(true);
      setError("");
      try {
        await fn(ctrl.signal);
      } catch (err) {
        if (!mounted.current || ctrl.signal.aborted) return;
        setError(err instanceof Error ? err.message : t.failed);
        await load(ctrl.signal);
      } finally {
        if (mounted.current && actionCtrl.current === ctrl) {
          actionCtrl.current = null;
          setBusy(false);
        }
      }
    },
    [load, t.failed],
  );

  async function handleCreate(e: FormEvent) {
    e.preventDefault();
    if (
      !name.trim() ||
      !purpose.trim() ||
      !verificationHint.trim() ||
      inputs.length === 0 ||
      permissions.length === 0
    ) {
      return;
    }
    await runAction(async (signal) => {
      const res = await createProjectTool(
        revision,
        {
          name: name.trim(),
          kind,
          initiator,
          purpose: purpose.trim(),
          inputs,
          permissions,
          verificationHint: verificationHint.trim(),
          spec: { metric },
        },
        signal,
      );
      applyTool(res.revision, res.tool);
      if (mounted.current) {
        setName("");
        setPurpose("");
        setVerificationHint("");
      }
    });
  }

  const activeSnapshot: SandboxSnapshot = snapshot ?? {
    goalTitle: "",
    subgoals: [],
    tasks: [],
  };

  return (
    <section className={s.root} aria-label={t.title}>
      <div className={s.header}>
        <div>
          <h2>{t.title}</h2>
          <p className={s.sub}>{t.subtitle}</p>
        </div>
      </div>

      <Notice error>{error}</Notice>

      {owner && (
        <form className={s.form} onSubmit={(e) => void handleCreate(e)}>
          <strong>{t.createHeading}</strong>
          <div className={s.grid}>
            <label className={s.field}>
              {t.name}
              <input value={name} onChange={(e) => setName(e.target.value)} required maxLength={80} />
            </label>
            <label className={s.field}>
              {t.kind}
              <select value={kind} onChange={(e) => setKind(e.target.value as ToolKind)}>
                <option value="tool">{t.kindTool}</option>
                <option value="extension">{t.kindExtension}</option>
                <option value="dashboard">{t.kindDashboard}</option>
              </select>
            </label>
            <label className={s.field}>
              {t.initiator}
              <select value={initiator} onChange={(e) => setInitiator(e.target.value as Initiator)}>
                <option value="captain">{t.initiatorCaptain}</option>
                <option value="officer">{t.initiatorOfficer}</option>
              </select>
            </label>
            <label className={s.field}>
              {t.metric}
              <select value={metric} onChange={(e) => setMetric(e.target.value as SandboxMetric)}>
                <option value="completion_rate">{t.metricCompletion}</option>
                <option value="status_counts">{t.metricStatus}</option>
                <option value="owner_workload">{t.metricOwners}</option>
                <option value="result_digest">{t.metricResults}</option>
                <option value="blocked_items">{t.metricBlocked}</option>
                <option value="subgoal_progress">{t.metricSubgoals}</option>
              </select>
            </label>
            <label className={s.field}>
              {t.purpose}
              <input value={purpose} onChange={(e) => setPurpose(e.target.value)} required maxLength={400} />
            </label>
            <label className={s.field}>
              {t.verificationHint}
              <input
                value={verificationHint}
                onChange={(e) => setVerificationHint(e.target.value)}
                required
                maxLength={300}
              />
            </label>
          </div>
          <div className={s.checks}>
            <strong>{t.inputs}:</strong>
            {SOURCE_OPTIONS.map((src) => (
              <label key={src}>
                <input
                  type="checkbox"
                  checked={inputs.includes(src)}
                  onChange={() => setInputs((prev) => toggleItem(prev, src))}
                />
                {src}
              </label>
            ))}
          </div>
          <div className={s.checks}>
            <strong>{t.permissions}:</strong>
            {PERM_OPTIONS.map((perm) => (
              <label key={perm}>
                <input
                  type="checkbox"
                  checked={permissions.includes(perm)}
                  onChange={() => setPermissions((prev) => toggleItem(prev, perm))}
                />
                {perm}
              </label>
            ))}
          </div>
          <div className={s.row}>
            <Button
              type="submit"
              variant="primary"
              disabled={
                busy ||
                effectivePaused ||
                !name.trim() ||
                !purpose.trim() ||
                !verificationHint.trim() ||
                inputs.length === 0 ||
                permissions.length === 0
              }
            >
              {t.createBtn}
            </Button>
          </div>
        </form>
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
