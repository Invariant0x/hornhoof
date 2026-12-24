import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { Blocks, Play, Plus, RefreshCw, Search, ShieldCheck, Trash2 } from "lucide-react";
import type { Directory, Feature } from "@contract";
import { Badge, Button, CutFrame, Field, Notice, Select, useInitialLoad, type SelectOption, Loading } from "#controls";
import { useCopy, useLocale, type Language } from "#locale";
import {
  DEFAULT_ENDPOINT,
  createSkill,
  deleteSkill,
  errorMessage,
  evaluateSkillRequest,
  fetchPromptProjection,
  fetchSkillsState,
  isConflictError,
  pickText,
  updateSkill,
  type BlockDef,
  type BlockKind,
  type BlockRef,
  type ComposedSkill,
  type EvalInput,
  type EvaluationReport,
  type InstructionBlock,
  type MutationResponse,
  type PromptProjection,
  type SkillDraft,
  type SkillTemplate,
  type SkillsState,
} from "./client";
import { copy } from "./labels";
import styles from "./skills.module.css";

export type SkillsProps = Partial<Feature> & {
  directory?: Directory;
  initialAgentId?: string;
  paused?: boolean;
  owner?: boolean;
  initialState?: SkillsState;
  onMutate?: () => void;
};

type PaneTab = "skills" | "catalog" | "prompt";

const GAME_ID = "hornhoof-ship";

/** The threshold of a block that has one and was given none. */
function fallbackThreshold(block: BlockDef): number {
  return block.defaultThreshold ?? (block.kind === "condition" ? 1 : 3);
}

/** A catalog block as a skill takes it: switched on, with its usual threshold. */
function blockRef(block: BlockDef): BlockRef {
  return {
    blockId: block.id,
    gameId: block.gameId,
    enabled: true,
    threshold: block.supportsThreshold ? fallbackThreshold(block) : undefined,
  };
}

function blankDraft(agentId: string | null = null): SkillDraft {
  return {
    gameId: GAME_ID,
    name: "",
    description: "",
    agentId,
    enabled: true,
    signal: { blockId: "sig-task-blocked", gameId: GAME_ID, enabled: true },
    condition: { blockId: "cond-blocked-count-gte", gameId: GAME_ID, enabled: true, threshold: 1 },
    action: { blockId: "act-escalate-blocker", gameId: GAME_ID, enabled: true },
    constraints: [
      { blockId: "cst-respect-pause", gameId: GAME_ID, enabled: true },
    ],
    instructionBlocks: [],
    customInstruction: "",
  };
}

function draftFromSkill(skill: ComposedSkill): SkillDraft {
  return {
    gameId: skill.gameId,
    name: skill.name,
    description: skill.description,
    agentId: skill.agentId ?? null,
    enabled: skill.enabled,
    signal: { ...skill.signal },
    condition: { ...skill.condition },
    action: { ...skill.action },
    constraints: skill.constraints.map((c) => ({ ...c })),
    instructionBlocks: skill.instructionBlocks.map((b) => ({ ...b })),
    customInstruction: skill.customInstruction,
  };
}

function draftFromTemplate(tpl: SkillTemplate, lang: Language, agentId: string | null = null): SkillDraft {
  return {
    gameId: tpl.gameId,
    name: pickText(tpl.title, lang),
    description: pickText(tpl.summary, lang),
    agentId,
    enabled: true,
    signal: { ...tpl.signal },
    condition: { ...tpl.condition },
    action: { ...tpl.action },
    constraints: tpl.constraints.map((c) => ({ ...c })),
    instructionBlocks: tpl.instructionBlocks.map((b) => ({ ...b })),
    customInstruction: "",
  };
}

function defaultEvalInput(signalId: string, paused: boolean): EvalInput {
  return {
    signalId,
    severity: 3,
    overdueDays: 2,
    blockedCount: 2,
    materials: 4,
    hasOwner: true,
    goalConfirmed: false,
    paused,
    contextNote: "",
  };
}

function Check({ checked, disabled, onChange, children }: {
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
  children: ReactNode;
}) {
  return (
    <label className={styles.checkRow}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.currentTarget.checked)} />
      {children}
    </label>
  );
}

function ThresholdInput({ label, disabled, value, onChange }: {
  label?: string;
  disabled: boolean;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <input
      type="number"
      className={styles.thresholdInput}
      aria-label={label}
      min={0}
      max={100000}
      disabled={disabled}
      value={value}
      onChange={(e) => onChange(Math.max(0, Number(e.currentTarget.value) || 0))}
    />
  );
}

/** One of the single places of a skill (signal, condition, action): its switch and the block in it. */
function Slot({ title, activeLabel, block, options, disabled, onToggle, onPick, children }: {
  title: string;
  activeLabel: string;
  block: BlockRef;
  options: SelectOption[];
  disabled: boolean;
  onToggle: (enabled: boolean) => void;
  onPick: (blockId: string) => void;
  children?: ReactNode;
}) {
  return (
    <div className={styles.slotCard}>
      <div className={styles.slotHeader}>
        <span>{title}</span>
        <Check checked={block.enabled} disabled={disabled} onChange={onToggle}>
          <span>{activeLabel}</span>
        </Check>
      </div>
      <Select value={block.blockId} onChange={onPick} options={options} aria-label={title} disabled={disabled} />
      {children}
    </div>
  );
}

function normalizeQuery(raw: string): string {
  return raw.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");
}

export default function Skills({
  endpoint = DEFAULT_ENDPOINT,
  directory,
  initialAgentId,
  paused: hostPaused = false,
  owner = true,
  initialState,
  onMutate,
}: SkillsProps) {
  const { language } = useLocale();
  const t = useCopy(copy);

  const agents = useMemo(() => {
    const list: { id: string; name: string }[] = [];
    const seen = new Set<string>();
    for (const member of directory?.members ?? []) {
      if (member.kind === "agent" && !seen.has(member.id)) {
        seen.add(member.id);
        list.push({ id: member.id, name: member.name });
      }
    }
    return list;
  }, [directory]);

  const validInitialAgent =
    initialAgentId && agents.some((a) => a.id === initialAgentId) ? initialAgentId : null;

  const [state, setState] = useState<SkillsState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [loadError, setLoadError] = useState("");
  const [tab, setTab] = useState<PaneTab>("skills");
  const [search, setSearch] = useState("");
  const [agentFilter, setAgentFilter] = useState<string>(validInitialAgent ?? "all");

  const [editingId, setEditingId] = useState<string | null>(
    initialState?.skills[0]?.id ?? null,
  );
  const [draft, setDraft] = useState<SkillDraft>(() =>
    initialState?.skills[0] ? draftFromSkill(initialState.skills[0]) : blankDraft(validInitialAgent),
  );
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [conflict, setConflict] = useState(false);

  const [prompt, setPrompt] = useState<PromptProjection | null>(null);
  const [promptError, setPromptError] = useState("");
  const [evalInput, setEvalInput] = useState<EvalInput>(() =>
    defaultEvalInput(
      initialState?.skills[0]?.signal.blockId ?? "sig-task-blocked",
      hostPaused,
    ),
  );
  const [evaluating, setEvaluating] = useState(false);
  const [evalReport, setEvalReport] = useState<EvaluationReport | null>(null);

  const paused = hostPaused || Boolean(state?.paused);
  const canEdit = owner && !paused;

  const promptAgentId = useMemo(() => {
    if (agentFilter !== "all" && agents.some((a) => a.id === agentFilter)) return agentFilter;
    if (draft.agentId && agents.some((a) => a.id === draft.agentId)) return draft.agentId;
    return agents[0]?.id ?? null;
  }, [agentFilter, agents, draft.agentId]);

  const loadState = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setLoadError("");
      try {
        const next = await fetchSkillsState(endpoint, signal);
        if (signal?.aborted) return;
        setState(next);
        setConflict(false);
        setEditingId((currentId) => {
          if (currentId && next.skills.some((s) => s.id === currentId)) {
            const found = next.skills.find((s) => s.id === currentId)!;
            setDraft(draftFromSkill(found));
            return currentId;
          }
          if (next.skills[0]) {
            setDraft(draftFromSkill(next.skills[0]));
            setEvalInput((prev) => ({ ...prev, signalId: next.skills[0]!.signal.blockId }));
            return next.skills[0].id;
          }
          return null;
        });
      } catch (err) {
        if (!signal?.aborted) setLoadError(errorMessage(err, t.loadError));
      } finally {
        if (!signal?.aborted) setLoading(false);
      }
    },
    [endpoint, t.loadError],
  );

  useInitialLoad(Boolean(initialState), loadState);

  // Every successful save replaces `state`, so this is also the read after a save.
  useEffect(() => {
    if (!state || initialState) return;
    setPromptError("");
    if (!promptAgentId) {
      setPrompt(null);
      return;
    }
    const ctrl = new AbortController();
    void fetchPromptProjection(promptAgentId, language, endpoint, ctrl.signal).then(
      (next) => {
        if (!ctrl.signal.aborted) setPrompt(next);
      },
      (err) => {
        if (ctrl.signal.aborted) return;
        setPrompt(null);
        setPromptError(errorMessage(err, t.promptError));
      },
    );
    return () => ctrl.abort();
  }, [state, initialState, promptAgentId, language, endpoint, t.promptError]);

  const catalogById = useMemo(() => {
    const map = new Map<string, BlockDef>();
    for (const block of state?.catalog ?? []) map.set(block.id, block);
    return map;
  }, [state]);

  const blocksByKind = useMemo(() => {
    const grouped: Record<BlockKind, BlockDef[]> = {
      signal: [],
      condition: [],
      action: [],
      constraint: [],
    };
    for (const block of state?.catalog ?? []) {
      grouped[block.kind].push(block);
    }
    return grouped;
  }, [state]);

  const query = normalizeQuery(search);

  const filteredSkills = useMemo(() => {
    const list = state?.skills ?? [];
    return list.filter((skill) => {
      if (agentFilter !== "all" && skill.agentId && skill.agentId !== agentFilter) {
        return false;
      }
      if (!query) return true;
      const parts = [
        skill.name,
        skill.description,
        skill.customInstruction,
        skill.signal.blockId,
        skill.condition.blockId,
        skill.action.blockId,
        ...skill.constraints.map((c) => c.blockId),
        ...skill.instructionBlocks.flatMap((b) => [b.title, b.text]),
      ];
      return normalizeQuery(parts.join(" ")).includes(query);
    });
  }, [state, agentFilter, query]);

  const filteredCatalog = useMemo(() => {
    const list = state?.catalog ?? [];
    if (!query) return list;
    return list.filter((b) => {
      const hay = normalizeQuery(
        [b.id, b.category, b.title.en, b.title.ru, b.title["pt-BR"], b.instruction.en, b.instruction.ru, b.instruction["pt-BR"]].join(" "),
      );
      return hay.includes(query);
    });
  }, [state, query]);

  const agentFilterOptions: SelectOption[] = useMemo(
    () => [
      { value: "all", label: t.allCrew },
      ...agents.map((a) => ({ value: a.id, label: a.name })),
    ],
    [agents, t.allCrew],
  );

  const assignAgentOptions: SelectOption[] = useMemo(() => {
    const opts: SelectOption[] = [
      { value: "__unassigned__", label: t.unassignedTemplate },
      ...agents.map((a) => ({ value: a.id, label: a.name })),
    ];
    if (draft.agentId && !agents.some((a) => a.id === draft.agentId)) {
      opts.push({
        value: draft.agentId,
        label: `${t.departedAgent} (${draft.agentId})`,
      });
    }
    return opts;
  }, [agents, draft.agentId, t.departedAgent, t.unassignedTemplate]);

  const templateOptions: SelectOption[] = useMemo(
    () => [
      { value: "", label: t.chooseTemplate },
      ...(state?.templates ?? []).map((tpl) => ({
        value: tpl.id,
        label: pickText(tpl.title, language),
      })),
    ],
    [state, language, t.chooseTemplate],
  );

  const blockOptions = useMemo(() => {
    const of = (kind: BlockKind): SelectOption[] =>
      blocksByKind[kind].map((b) => ({ value: b.id, label: pickText(b.title, language) }));
    return { signal: of("signal"), condition: of("condition"), action: of("action") };
  }, [blocksByKind, language]);

  /** Puts a draft into the builder and the check, without the messages and the report of the one before. */
  function openDraft(id: string | null, next: SkillDraft) {
    setEditingId(id);
    setDraft(next);
    setEvalInput((prev) => ({ ...prev, signalId: next.signal.blockId }));
    setEvalReport(null);
    setError("");
    setNotice("");
  }

  const filteredAgentId = agents.some((a) => a.id === agentFilter) ? agentFilter : null;

  function selectSkillForEdit(skill: ComposedSkill) {
    openDraft(skill.id, draftFromSkill(skill));
  }

  function startNewSkill() {
    openDraft(null, blankDraft(filteredAgentId));
  }

  function applyTemplate(templateId: string) {
    const tpl = state?.templates.find((item) => item.id === templateId);
    if (tpl) openDraft(null, draftFromTemplate(tpl, language, filteredAgentId));
  }

  function applyCatalogBlock(block: BlockDef) {
    setError("");
    setNotice("");
    if (block.kind === "signal") setEvalInput((prev) => ({ ...prev, signalId: block.id }));
    setDraft((prev) => {
      if (block.kind !== "constraint") return { ...prev, [block.kind]: blockRef(block) };
      if (prev.constraints.some((c) => c.blockId === block.id)) return prev;
      return { ...prev, constraints: [...prev.constraints, blockRef(block)] };
    });
  }

  function toggleConstraint(block: BlockDef) {
    setDraft((prev) => ({
      ...prev,
      constraints: prev.constraints.some((c) => c.blockId === block.id)
        ? prev.constraints.filter((c) => c.blockId !== block.id)
        : [...prev.constraints, blockRef(block)],
    }));
  }

  function patchConstraint(blockId: string, patch: Partial<BlockRef>) {
    setDraft({
      ...draft,
      constraints: draft.constraints.map((c) => (c.blockId === blockId ? { ...c, ...patch } : c)),
    });
  }

  function patchInstruction(index: number, patch: Partial<InstructionBlock>) {
    setDraft({
      ...draft,
      instructionBlocks: draft.instructionBlocks.map((b, i) => (i === index ? { ...b, ...patch } : b)),
    });
  }

  /** One change of the stored skills: the request, the new list, `done` for the form, then the notice. */
  async function mutate(
    request: (revision: number) => Promise<MutationResponse>,
    done: (res: MutationResponse) => void,
    success: string,
  ) {
    if (!state || !canEdit) return;
    setSaving(true);
    setError("");
    setNotice("");
    setConflict(false);
    try {
      const res = await request(state.revision);
      setState((prev) => (prev ? { ...prev, revision: res.revision, skills: res.skills } : prev));
      done(res);
      setNotice(success);
      onMutate?.();
    } catch (err) {
      if (isConflictError(err)) setConflict(true);
      setError(errorMessage(err, t.genericError));
    } finally {
      setSaving(false);
    }
  }

  function patchSlot(slot: "signal" | "condition" | "action", patch: Partial<BlockRef>) {
    setDraft({ ...draft, [slot]: { ...draft[slot], ...patch } });
  }

  async function handleSave() {
    if (!state || !canEdit) return;
    await mutate(
      (revision) =>
        editingId
          ? updateSkill(editingId, draft, revision, endpoint)
          : createSkill(draft, revision, endpoint),
      (res) => {
        if (!res.skill) return;
        setEditingId(res.skill.id);
        setDraft(draftFromSkill(res.skill));
      },
      t.savedNotice,
    );
  }

  async function handleQuickToggle(skill: ComposedSkill) {
    const nextDraft = { ...draftFromSkill(skill), enabled: !skill.enabled };
    await mutate(
      (revision) => updateSkill(skill.id, nextDraft, revision, endpoint),
      (res) => {
        if (editingId === skill.id && res.skill) setDraft(draftFromSkill(res.skill));
      },
      t.savedNotice,
    );
  }

  async function handleDelete(skill: ComposedSkill) {
    if (skill.builtIn) return;
    await mutate(
      (revision) => deleteSkill(skill.id, revision, endpoint),
      (res) => {
        if (editingId !== skill.id) return;
        const fallback = res.skills[0];
        if (fallback) {
          setEditingId(fallback.id);
          setDraft(draftFromSkill(fallback));
        } else {
          startNewSkill();
        }
      },
      t.deletedNotice,
    );
  }

  async function handleEvaluate() {
    setEvaluating(true);
    setError("");
    try {
      const report = await evaluateSkillRequest(
        {
          draft,
          input: evalInput,
          lang: language,
        },
        endpoint,
      );
      setEvalReport(report);
    } catch (err) {
      setError(errorMessage(err, t.genericError));
    } finally {
      setEvaluating(false);
    }
  }

  const activeConditionDef = catalogById.get(draft.condition.blockId);

  const simNumbers = [
    { key: "severity", label: t.simSeverity, min: 1, max: 5 },
    { key: "blockedCount", label: t.simBlockedCount, min: 0 },
    { key: "overdueDays", label: t.simOverdueDays, min: 0 },
    { key: "materials", label: t.simMaterials, min: 0 },
  ] as const;
  const simSwitches = [
    { key: "paused", label: t.simPaused },
    { key: "goalConfirmed", label: t.simGoalConfirmed },
  ] as const;

  if (!state && (loading || loadError)) {
    return (
      <section className={styles.shell} aria-label={t.heading}>
        <Loading text={t.loading} error={!loading && loadError} onRetry={() => void loadState()} />
      </section>
    );
  }

  return (
    <section className={styles.shell} aria-label={t.heading}>
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h2>{t.heading}</h2>
        </div>
        <div className={styles.headerActions}>
          <Button variant="primary" disabled={!canEdit} onClick={startNewSkill}>
            <Plus size={16} aria-hidden />
            {t.newSkill}
          </Button>
          <Button variant="ghost" onClick={() => void loadState()} aria-label={t.reloadLatest}>
            <RefreshCw size={15} aria-hidden />
          </Button>
        </div>
      </header>

      {paused && (
        <div className={styles.bannerRow}>
          <Notice>{t.pausedNotice}</Notice>
        </div>
      )}
      {!owner && (
        <div className={styles.bannerRow}>
          <Notice>{t.readOnlyNotice}</Notice>
        </div>
      )}
      {agents.length === 0 && (
        <div className={styles.bannerRow}>
          <Notice>{t.noAgentsNotice}</Notice>
        </div>
      )}
      {conflict && (
        <div className={styles.bannerRow} data-tone="error">
          <Notice error>{t.conflictNotice}</Notice>
          <Button variant="secondary" onClick={() => void loadState()}>
            <RefreshCw size={15} aria-hidden />
            {t.reloadLatest}
          </Button>
        </div>
      )}
      {error && !conflict && (
        <div className={styles.bannerRow} data-tone="error">
          <Notice error>{error}</Notice>
        </div>
      )}
      {notice && !error && (
        <div className={styles.bannerRow}>
          <Notice>{notice}</Notice>
        </div>
      )}

      <div className={styles.toolbar}>
        <div className={styles.searchWrap}>
          <Search aria-hidden />
          <input
            type="search"
            className={styles.searchInput}
            value={search}
            onChange={(e) => setSearch(e.currentTarget.value)}
            placeholder={t.searchPlaceholder}
            aria-label={t.searchPlaceholder}
          />
        </div>
        <Select
          value={agentFilter}
          onChange={setAgentFilter}
          options={agentFilterOptions}
          aria-label={t.agentFilter}
        />
        <Select
          value=""
          onChange={applyTemplate}
          options={templateOptions}
          aria-label={t.fromTemplate}
          disabled={!canEdit}
        />
      </div>

      <div className={styles.workspace}>
        <div className={styles.pane}>
          <div className={styles.tabs} role="tablist" aria-label={t.heading}>
            {(
              [
                ["skills", `${t.tabSkills} (${filteredSkills.length})`],
                ["catalog", `${t.tabCatalog} (${filteredCatalog.length})`],
                ["prompt", t.tabPrompt],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                role="tab"
                className={styles.tab}
                aria-selected={tab === id}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>

          {tab === "skills" && (
            <div className={styles.list}>
              {filteredSkills.length === 0 ? (
                <div className={styles.empty}>{t.emptySkills}</div>
              ) : (
                filteredSkills.map((skill) => {
                  const sig = catalogById.get(skill.signal.blockId);
                  const cond = catalogById.get(skill.condition.blockId);
                  const act = catalogById.get(skill.action.blockId);
                  const activeAgent = skill.agentId
                    ? agents.find((a) => a.id === skill.agentId)
                    : undefined;
                  const agentLabel = !skill.agentId
                    ? t.unassignedTemplate
                    : activeAgent
                      ? activeAgent.name
                      : `${t.departedAgent} (${skill.agentId})`;
                  return (
                    <CutFrame
                      as="article"
                      key={skill.id}
                      className={styles.card}
                      data-selected={editingId === skill.id}
                    >
                      <div className={styles.cardHead}>
                        <h3 className={styles.cardTitle}>{skill.name}</h3>
                        <div className={styles.cardMeta}>
                          {skill.builtIn && <Badge>{t.builtInBadge}</Badge>}
                          <Badge>{skill.enabled ? t.enabledBadge : t.disabledBadge}</Badge>
                          <Badge>{agentLabel}</Badge>
                        </div>
                      </div>
                      {skill.description && <p className={styles.cardDesc}>{skill.description}</p>}
                      <div className={styles.flowChips}>
                        <span className={styles.chip} data-off={!skill.signal.enabled}>
                          {t.kindLabel.signal}: {sig ? pickText(sig.title, language) : skill.signal.blockId}
                        </span>
                        <span className={styles.chip} data-off={!skill.condition.enabled}>
                          {t.kindLabel.condition}: {cond ? pickText(cond.title, language) : skill.condition.blockId}
                          {skill.condition.threshold !== undefined ? ` (${skill.condition.threshold})` : ""}
                        </span>
                        <span className={styles.chip} data-off={!skill.action.enabled}>
                          {t.kindLabel.action}: {act ? pickText(act.title, language) : skill.action.blockId}
                        </span>
                        {skill.constraints.map((c) => {
                          const cdef = catalogById.get(c.blockId);
                          return (
                            <span key={c.blockId} className={styles.chip} data-off={!c.enabled}>
                              {t.kindLabel.constraint}: {cdef ? pickText(cdef.title, language) : c.blockId}
                            </span>
                          );
                        })}
                      </div>
                      <div className={styles.cardActions}>
                        <Button variant="secondary" onClick={() => selectSkillForEdit(skill)}>
                          {t.edit}
                        </Button>
                        <Button
                          variant="ghost"
                          disabled={!canEdit || saving}
                          onClick={() => void handleQuickToggle(skill)}
                        >
                          {skill.enabled ? t.toggleOff : t.toggleOn}
                        </Button>
                        {!skill.builtIn && (
                          <Button
                            variant="danger"
                            disabled={!canEdit || saving}
                            onClick={() => void handleDelete(skill)}
                          >
                            <Trash2 size={14} aria-hidden />
                            {t.remove}
                          </Button>
                        )}
                      </div>
                    </CutFrame>
                  );
                })
              )}
            </div>
          )}

          {tab === "catalog" && (
            <div className={styles.list}>
              {filteredCatalog.length === 0 ? (
                <div className={styles.empty}>{t.emptyCatalog}</div>
              ) : (
                filteredCatalog.map((block) => (
                  <CutFrame as="article" key={block.id} className={styles.card}>
                    <div className={styles.cardHead}>
                      <h3 className={styles.cardTitle}>{pickText(block.title, language)}</h3>
                      <div className={styles.cardMeta}>
                        <Badge>{t.kindLabel[block.kind]}</Badge>
                        {block.firstOfficerDefault && <Badge>{t.firstOfficerLabel}</Badge>}
                      </div>
                    </div>
                    <p className={styles.cardDesc}>{pickText(block.instruction, language)}</p>
                    <div className={styles.cardActions}>
                      <Button
                        variant="secondary"
                        disabled={!canEdit}
                        onClick={() => applyCatalogBlock(block)}
                      >
                        <Blocks size={14} aria-hidden />
                        {t.useBlock}
                      </Button>
                    </div>
                  </CutFrame>
                ))
              )}
            </div>
          )}

          {tab === "prompt" && (
            <CutFrame as="section" className={styles.sectionBox} aria-label={t.promptHeading}>
              <div className={styles.cardHead}>
                <h3 className={styles.sectionTitle}>{t.promptHeading}</h3>
                {prompt && (
                  <div className={styles.cardMeta}>
                    <Badge>{t.promptIncludedCount(prompt.included.length)}</Badge>
                    <Badge>{t.promptExcludedCount(prompt.excludedBlockIds.length)}</Badge>
                  </div>
                )}
              </div>
              {!promptAgentId ? (
                <div className={styles.empty}>{t.promptNoAgents}</div>
              ) : promptError ? (
                <Notice error>{promptError}</Notice>
              ) : prompt?.compiledText ? (
                <pre className={styles.promptPre}>{prompt.compiledText}</pre>
              ) : (
                <div className={styles.empty}>{t.promptEmpty}</div>
              )}
            </CutFrame>
          )}
        </div>

        <div className={styles.pane}>
          <CutFrame as="section" className={styles.sectionBox} aria-label={editingId ? t.builderTitleEdit : t.builderTitleNew}>
            <div className={styles.cardHead}>
              <h3 className={styles.sectionTitle}>
                {editingId ? t.builderTitleEdit : t.builderTitleNew}
              </h3>
              <Badge>{state?.gameId ?? GAME_ID}</Badge>
            </div>

            <Field
              label={t.skillName}
              value={draft.name}
              placeholder={t.skillNamePlaceholder}
              disabled={!canEdit}
              maxLength={80}
              onChange={(e) => setDraft({ ...draft, name: e.currentTarget.value })}
            />

            <Field
              label={t.skillDesc}
              value={draft.description}
              placeholder={t.skillDescPlaceholder}
              disabled={!canEdit}
              maxLength={400}
              onChange={(e) => setDraft({ ...draft, description: e.currentTarget.value })}
            />

            <div className={styles.slotGrid}>
              <div className={styles.slotCard}>
                <span className={styles.slotHeader}>{t.assignAgent}</span>
                <Select
                  value={draft.agentId ?? "__unassigned__"}
                  onChange={(v) => setDraft({ ...draft, agentId: v === "__unassigned__" ? null : v })}
                  options={assignAgentOptions}
                  aria-label={t.assignAgent}
                  disabled={!canEdit}
                />
              </div>
              <div className={styles.slotCard}>
                <span className={styles.slotHeader}>{t.enabledBadge}</span>
                <Check checked={draft.enabled} disabled={!canEdit} onChange={(enabled) => setDraft({ ...draft, enabled })}>
                  <span>{t.skillEnabled}</span>
                </Check>
              </div>
            </div>

            <div className={styles.slotGrid}>
              <Slot
                title={t.signalSlot}
                activeLabel={t.blockActive}
                block={draft.signal}
                options={blockOptions.signal}
                disabled={!canEdit}
                onToggle={(enabled) => patchSlot("signal", { enabled })}
                onPick={(id) => {
                  patchSlot("signal", { blockId: id, gameId: GAME_ID });
                  setEvalInput((prev) => ({ ...prev, signalId: id }));
                }}
              />
              <Slot
                title={t.conditionSlot}
                activeLabel={t.blockActive}
                block={draft.condition}
                options={blockOptions.condition}
                disabled={!canEdit}
                onToggle={(enabled) => patchSlot("condition", { enabled })}
                onPick={(id) => {
                  const def = catalogById.get(id);
                  patchSlot("condition", {
                    blockId: id,
                    gameId: GAME_ID,
                    threshold: def?.supportsThreshold ? fallbackThreshold(def) : undefined,
                  });
                }}
              >
                {activeConditionDef?.supportsThreshold && (
                  <label className={styles.checkRow}>
                    <span>{t.thresholdLabel}</span>
                    <ThresholdInput
                      disabled={!canEdit}
                      value={draft.condition.threshold ?? fallbackThreshold(activeConditionDef)}
                      onChange={(threshold) => patchSlot("condition", { threshold })}
                    />
                  </label>
                )}
              </Slot>
              <Slot
                title={t.actionSlot}
                activeLabel={t.blockActive}
                block={draft.action}
                options={blockOptions.action}
                disabled={!canEdit}
                onToggle={(enabled) => patchSlot("action", { enabled })}
                onPick={(id) => patchSlot("action", { blockId: id, gameId: GAME_ID })}
              />
            </div>

            <div className={styles.constraintList}>
              <span className={styles.slotHeader}>{t.constraintsSlot}</span>
              {blocksByKind.constraint.map((block) => {
                const selected = draft.constraints.find((c) => c.blockId === block.id);
                return (
                  <div key={block.id} className={styles.constraintItem}>
                    <Check checked={Boolean(selected)} disabled={!canEdit} onChange={() => toggleConstraint(block)}>
                      <span className={styles.constraintText}>
                        <strong>{pickText(block.title, language)}</strong>
                        <small>{pickText(block.instruction, language)}</small>
                      </span>
                    </Check>
                    {selected && (
                      <div className={styles.cardMeta}>
                        {block.supportsThreshold && (
                          <ThresholdInput
                            label={`${pickText(block.title, language)} · ${t.thresholdLabel}`}
                            disabled={!canEdit}
                            value={selected.threshold ?? fallbackThreshold(block)}
                            onChange={(threshold) => patchConstraint(block.id, { threshold })}
                          />
                        )}
                        <Check checked={selected.enabled} disabled={!canEdit} onChange={(enabled) => patchConstraint(block.id, { enabled })}>
                          <span>{t.blockActive}</span>
                        </Check>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>

            <div className={styles.constraintList}>
              <div className={styles.cardHead}>
                <span className={styles.slotHeader}>{t.instructionBlocksTitle}</span>
                <Button
                  variant="ghost"
                  disabled={!canEdit || draft.instructionBlocks.length >= 16}
                  onClick={() =>
                    setDraft({
                      ...draft,
                      instructionBlocks: [
                        ...draft.instructionBlocks,
                        {
                          id: `blk-${Date.now().toString(36)}`,
                          title: "",
                          text: "",
                          enabled: true,
                        },
                      ],
                    })
                  }
                >
                  <Plus size={14} aria-hidden />
                  {t.addInstructionBlock}
                </Button>
              </div>
              {draft.instructionBlocks.map((ib, idx) => (
                <div key={ib.id} className={styles.instructionBlockCard}>
                  <div className={styles.instructionBlockHead}>
                    <input
                      type="text"
                      value={ib.title}
                      disabled={!canEdit}
                      placeholder={t.instructionTitlePlaceholder}
                      aria-label={t.instructionTitlePlaceholder}
                      onChange={(e) => patchInstruction(idx, { title: e.currentTarget.value })}
                    />
                    <Check checked={ib.enabled} disabled={!canEdit} onChange={(enabled) => patchInstruction(idx, { enabled })}>
                      <span>{t.blockActive}</span>
                    </Check>
                    <Button
                      variant="ghost"
                      disabled={!canEdit}
                      aria-label={t.remove}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          instructionBlocks: draft.instructionBlocks.filter((_, i) => i !== idx),
                        })
                      }
                    >
                      <Trash2 size={14} aria-hidden />
                    </Button>
                  </div>
                  <textarea
                    className={styles.textarea}
                    value={ib.text}
                    disabled={!canEdit}
                    placeholder={t.instructionTextPlaceholder}
                    aria-label={t.instructionTextPlaceholder}
                    onChange={(e) => patchInstruction(idx, { text: e.currentTarget.value })}
                  />
                </div>
              ))}
            </div>

            <label className={styles.constraintList}>
              <span className={styles.slotHeader}>{t.customInstructionLabel}</span>
              <textarea
                className={styles.textarea}
                value={draft.customInstruction}
                disabled={!canEdit}
                placeholder={t.customInstructionPlaceholder}
                onChange={(e) => setDraft({ ...draft, customInstruction: e.currentTarget.value })}
              />
            </label>

            <div className={styles.formActions}>
              <Button variant="ghost" onClick={startNewSkill} disabled={!canEdit || saving}>
                {t.cancelEdit}
              </Button>
              <Button variant="primary" disabled={!canEdit || saving} onClick={() => void handleSave()}>
                {saving ? t.saving : t.saveSkill}
              </Button>
            </div>
          </CutFrame>

          <CutFrame as="section" className={styles.sectionBox} aria-label={t.simulatorHeading}>
            <div className={styles.cardHead}>
              <h3 className={styles.sectionTitle}>{t.simulatorHeading}</h3>
              <ShieldCheck size={18} aria-hidden />
            </div>

            <div className={styles.simGrid}>
              <div className={styles.slotCard}>
                <span className={styles.slotHeader}>{t.simSignal}</span>
                <Select
                  value={evalInput.signalId}
                  onChange={(val) => setEvalInput({ ...evalInput, signalId: val })}
                  options={blockOptions.signal}
                  aria-label={t.simSignal}
                />
              </div>
              {simNumbers.map((field) => (
                <Field
                  key={field.key}
                  label={field.label}
                  type="number"
                  min={field.min}
                  max={"max" in field ? field.max : undefined}
                  value={evalInput[field.key]}
                  onChange={(e) => {
                    const value = Math.max(field.min, Number(e.currentTarget.value) || field.min);
                    setEvalInput({ ...evalInput, [field.key]: "max" in field ? Math.min(field.max, value) : value });
                  }}
                />
              ))}
            </div>

            <Field
              label={t.simContextNote}
              value={evalInput.contextNote}
              placeholder={t.simContextPlaceholder}
              onChange={(e) => setEvalInput({ ...evalInput, contextNote: e.currentTarget.value })}
            />

            <div className={styles.simChecks}>
              {simSwitches.map((item) => (
                <Check key={item.key} checked={evalInput[item.key]} onChange={(on) => setEvalInput({ ...evalInput, [item.key]: on })}>
                  <span>{item.label}</span>
                </Check>
              ))}
            </div>

            <div className={styles.formActions}>
              <Button variant="secondary" disabled={evaluating} onClick={() => void handleEvaluate()}>
                <Play size={15} aria-hidden />
                {evaluating ? t.runningCheck : t.runCheck}
              </Button>
            </div>

            {evalReport && (
              <div className={styles.resultBox} data-status={evalReport.status} role="status">
                <div className={styles.cardHead}>
                  <strong>{t.statusLabel[evalReport.status]}</strong>
                  <div className={styles.cardMeta}>
                  </div>
                </div>
                {evalReport.proposal && (
                  <p className={styles.cardDesc}>
                    <strong>{t.proposalLabel}:</strong> {evalReport.proposal}
                  </p>
                )}
                <p className={styles.cardDesc}>
                  <strong>{t.explanationLabel}:</strong> {evalReport.explanation}
                </p>
                <p className={styles.hint}>
                  {t.fingerprintLabel}: <code className={styles.hashCode}>{evalReport.fingerprint}</code>
                </p>
                <ul className={styles.stepList}>
                  {evalReport.steps.map((step) => (
                    <li
                      key={`${step.kind}:${step.blockId}`}
                      className={styles.stepRow}
                      data-passed={step.passed}
                      data-enabled={step.enabled}
                    >
                      <Badge>
                        {t.kindLabel[step.kind]} · {!step.enabled ? t.stepDisabled : step.passed ? t.stepPassed : t.stepFailed}
                      </Badge>
                      <strong>{step.title}</strong>
                      <span>{step.detail}</span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </CutFrame>
        </div>
      </div>
    </section>
  );
}
