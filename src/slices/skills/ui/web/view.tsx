import { useCallback, useEffect, useMemo, useState } from "react";
import { Blocks, Play, Plus, RefreshCw, Search, ShieldCheck, Trash2 } from "lucide-react";
import type { Directory, Feature } from "@contract";
import { Badge, Button, CutFrame, Field, Notice, Select, type SelectOption } from "#controls";
import { useCopy, useLocale } from "#locale";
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
  type ComposedSkill,
  type EvalInput,
  type EvaluationReport,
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

function blankDraft(agentId: string | null = null): SkillDraft {
  return {
    gameId: "hornhoof-ship",
    name: "",
    description: "",
    agentId,
    enabled: true,
    signal: { blockId: "sig-task-blocked", gameId: "hornhoof-ship", enabled: true },
    condition: { blockId: "cond-blocked-count-gte", gameId: "hornhoof-ship", enabled: true, threshold: 1 },
    action: { blockId: "act-escalate-blocker", gameId: "hornhoof-ship", enabled: true },
    constraints: [
      { blockId: "cst-captain-approval", gameId: "hornhoof-ship", enabled: true },
      { blockId: "cst-respect-pause", gameId: "hornhoof-ship", enabled: true },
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

function draftFromTemplate(tpl: SkillTemplate, lang: "en" | "ru" | "pt-BR", agentId: string | null = null): SkillDraft {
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
    hasEvidence: true,
    requestedItems: 1,
    contextNote: "",
  };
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

  const selectedRealAgentId = useMemo(() => {
    if (agentFilter !== "all" && agents.some((a) => a.id === agentFilter)) return agentFilter;
    if (draft.agentId && agents.some((a) => a.id === draft.agentId)) return draft.agentId;
    return agents[0]?.id ?? null;
  }, [agentFilter, agents, draft.agentId]);

  const promptAgentId = selectedRealAgentId;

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

  useEffect(() => {
    if (initialState) return;
    const ctrl = new AbortController();
    void loadState(ctrl.signal);
    return () => ctrl.abort();
  }, [initialState, loadState]);

  const refreshPrompt = useCallback(
    async (agentId: string | null, signal?: AbortSignal) => {
      if (!agentId) {
        setPrompt(null);
        setPromptError("");
        return;
      }
      if (initialState && !state) return;
      setPromptError("");
      try {
        const next = await fetchPromptProjection(agentId, language, endpoint, signal);
        if (!signal?.aborted) setPrompt(next);
      } catch (err) {
        if (!signal?.aborted) {
          setPrompt(null);
          setPromptError(errorMessage(err, t.promptError));
        }
      }
    },
    [endpoint, initialState, language, state, t.promptError],
  );

  useEffect(() => {
    if (!state || initialState) return;
    const ctrl = new AbortController();
    void refreshPrompt(promptAgentId, ctrl.signal);
    return () => ctrl.abort();
  }, [state, initialState, promptAgentId, language, refreshPrompt]);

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

  const signalOptions: SelectOption[] = useMemo(
    () =>
      blocksByKind.signal.map((b) => ({
        value: b.id,
        label: pickText(b.title, language),
      })),
    [blocksByKind.signal, language],
  );

  const conditionOptions: SelectOption[] = useMemo(
    () =>
      blocksByKind.condition.map((b) => ({
        value: b.id,
        label: pickText(b.title, language),
      })),
    [blocksByKind.condition, language],
  );

  const actionOptions: SelectOption[] = useMemo(
    () =>
      blocksByKind.action.map((b) => ({
        value: b.id,
        label: pickText(b.title, language),
      })),
    [blocksByKind.action, language],
  );

  function selectSkillForEdit(skill: ComposedSkill) {
    setEditingId(skill.id);
    setDraft(draftFromSkill(skill));
    setEvalInput((prev) => ({ ...prev, signalId: skill.signal.blockId }));
    setEvalReport(null);
    setError("");
    setNotice("");
  }

  function startNewSkill() {
    setEditingId(null);
    const targetAgent =
      agentFilter !== "all" && agents.some((a) => a.id === agentFilter) ? agentFilter : null;
    const next = blankDraft(targetAgent);
    setDraft(next);
    setEvalInput((prev) => ({ ...prev, signalId: next.signal.blockId }));
    setEvalReport(null);
    setError("");
    setNotice("");
  }

  function applyTemplate(templateId: string) {
    if (!templateId || !state) return;
    const tpl = state.templates.find((item) => item.id === templateId);
    if (!tpl) return;
    setEditingId(null);
    const targetAgent =
      agentFilter !== "all" && agents.some((a) => a.id === agentFilter) ? agentFilter : null;
    const next = draftFromTemplate(tpl, language, targetAgent);
    setDraft(next);
    setEvalInput((prev) => ({ ...prev, signalId: next.signal.blockId }));
    setEvalReport(null);
    setError("");
    setNotice("");
  }

  function useCatalogBlock(block: BlockDef) {
    setError("");
    setNotice("");
    setDraft((prev) => {
      if (block.kind === "signal") {
        setEvalInput((sim) => ({ ...sim, signalId: block.id }));
        return {
          ...prev,
          signal: { blockId: block.id, gameId: block.gameId, enabled: true },
        };
      }
      if (block.kind === "condition") {
        return {
          ...prev,
          condition: {
            blockId: block.id,
            gameId: block.gameId,
            enabled: true,
            threshold: block.supportsThreshold ? (block.defaultThreshold ?? 1) : undefined,
          },
        };
      }
      if (block.kind === "action") {
        return {
          ...prev,
          action: { blockId: block.id, gameId: block.gameId, enabled: true },
        };
      }
      const exists = prev.constraints.some((c) => c.blockId === block.id);
      if (exists) return prev;
      return {
        ...prev,
        constraints: [
          ...prev.constraints,
          {
            blockId: block.id,
            gameId: block.gameId,
            enabled: true,
            threshold: block.supportsThreshold ? (block.defaultThreshold ?? 3) : undefined,
          },
        ],
      };
    });
  }

  function toggleConstraint(block: BlockDef) {
    setDraft((prev) => {
      const exists = prev.constraints.some((c) => c.blockId === block.id);
      if (exists) {
        return {
          ...prev,
          constraints: prev.constraints.filter((c) => c.blockId !== block.id),
        };
      }
      return {
        ...prev,
        constraints: [
          ...prev.constraints,
          {
            blockId: block.id,
            gameId: block.gameId,
            enabled: true,
            threshold: block.supportsThreshold ? (block.defaultThreshold ?? 3) : undefined,
          },
        ],
      };
    });
  }

  async function handleSave() {
    if (!state || !canEdit) return;
    if (draft.constraints.length === 0) {
      setError(t.validationConstraint);
      return;
    }
    setSaving(true);
    setError("");
    setNotice("");
    setConflict(false);
    try {
      const res = editingId
        ? await updateSkill(editingId, draft, state.revision, endpoint)
        : await createSkill(draft, state.revision, endpoint);
      setState((prev) =>
        prev ? { ...prev, revision: res.revision, skills: res.skills } : prev,
      );
      if (res.skill) {
        setEditingId(res.skill.id);
        setDraft(draftFromSkill(res.skill));
      }
      setNotice(t.savedNotice);
      onMutate?.();
      if (!initialState) void refreshPrompt(promptAgentId);
    } catch (err) {
      if (isConflictError(err)) setConflict(true);
      setError(errorMessage(err, t.genericError));
    } finally {
      setSaving(false);
    }
  }

  async function handleQuickToggle(skill: ComposedSkill) {
    if (!state || !canEdit) return;
    setSaving(true);
    setError("");
    setNotice("");
    setConflict(false);
    const nextDraft = { ...draftFromSkill(skill), enabled: !skill.enabled };
    try {
      const res = await updateSkill(skill.id, nextDraft, state.revision, endpoint);
      setState((prev) =>
        prev ? { ...prev, revision: res.revision, skills: res.skills } : prev,
      );
      if (editingId === skill.id && res.skill) {
        setDraft(draftFromSkill(res.skill));
      }
      setNotice(t.savedNotice);
      onMutate?.();
      if (!initialState) void refreshPrompt(promptAgentId);
    } catch (err) {
      if (isConflictError(err)) setConflict(true);
      setError(errorMessage(err, t.genericError));
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete(skill: ComposedSkill) {
    if (!state || !canEdit || skill.builtIn) return;
    setSaving(true);
    setError("");
    setNotice("");
    setConflict(false);
    try {
      const res = await deleteSkill(skill.id, state.revision, endpoint);
      setState((prev) =>
        prev ? { ...prev, revision: res.revision, skills: res.skills } : prev,
      );
      if (editingId === skill.id) {
        const fallback = res.skills[0];
        if (fallback) {
          setEditingId(fallback.id);
          setDraft(draftFromSkill(fallback));
        } else {
          startNewSkill();
        }
      }
      setNotice(t.deletedNotice);
      onMutate?.();
      if (!initialState) void refreshPrompt(promptAgentId);
    } catch (err) {
      if (isConflictError(err)) setConflict(true);
      setError(errorMessage(err, t.genericError));
    } finally {
      setSaving(false);
    }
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

  if (loading && !state) {
    return (
      <section className={styles.shell} aria-label={t.heading}>
        <Notice>{t.loading}</Notice>
      </section>
    );
  }

  if (loadError && !state) {
    return (
      <section className={styles.shell} aria-label={t.heading}>
        <div className={styles.bannerRow} data-tone="error">
          <Notice error>{loadError}</Notice>
          <Button variant="secondary" onClick={() => void loadState()}>
            <RefreshCw size={15} aria-hidden />
            {t.retry}
          </Button>
        </div>
      </section>
    );
  }

  return (
    <section className={styles.shell} aria-label={t.heading}>
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h2>{t.heading}</h2>
          <p>{t.subtitle}</p>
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
            <button
              type="button"
              role="tab"
              className={styles.tab}
              aria-selected={tab === "skills"}
              onClick={() => setTab("skills")}
            >
              {t.tabSkills} ({filteredSkills.length})
            </button>
            <button
              type="button"
              role="tab"
              className={styles.tab}
              aria-selected={tab === "catalog"}
              onClick={() => setTab("catalog")}
            >
              {t.tabCatalog} ({filteredCatalog.length})
            </button>
            <button
              type="button"
              role="tab"
              className={styles.tab}
              aria-selected={tab === "prompt"}
              onClick={() => setTab("prompt")}
            >
              {t.tabPrompt}
            </button>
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
              <p className={styles.hint}>{t.foreignGameHint}</p>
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
                        onClick={() => useCatalogBlock(block)}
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
              <p className={styles.hint}>{t.promptHint}</p>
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
              <Badge>{state?.gameId ?? "hornhoof-ship"}</Badge>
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
                <label className={styles.checkRow}>
                  <input
                    type="checkbox"
                    checked={draft.enabled}
                    disabled={!canEdit}
                    onChange={(e) => setDraft({ ...draft, enabled: e.currentTarget.checked })}
                  />
                  <span>{t.skillEnabled}</span>
                </label>
              </div>
            </div>

            <div className={styles.slotGrid}>
              <div className={styles.slotCard}>
                <div className={styles.slotHeader}>
                  <span>{t.signalSlot}</span>
                  <label className={styles.checkRow}>
                    <input
                      type="checkbox"
                      checked={draft.signal.enabled}
                      disabled={!canEdit}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          signal: { ...draft.signal, enabled: e.currentTarget.checked },
                        })
                      }
                    />
                    <span>{t.blockActive}</span>
                  </label>
                </div>
                <Select
                  value={draft.signal.blockId}
                  onChange={(id) => {
                    setDraft({
                      ...draft,
                      signal: { ...draft.signal, blockId: id, gameId: "hornhoof-ship" },
                    });
                    setEvalInput((prev) => ({ ...prev, signalId: id }));
                  }}
                  options={signalOptions}
                  aria-label={t.signalSlot}
                  disabled={!canEdit}
                />
              </div>

              <div className={styles.slotCard}>
                <div className={styles.slotHeader}>
                  <span>{t.conditionSlot}</span>
                  <label className={styles.checkRow}>
                    <input
                      type="checkbox"
                      checked={draft.condition.enabled}
                      disabled={!canEdit}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          condition: { ...draft.condition, enabled: e.currentTarget.checked },
                        })
                      }
                    />
                    <span>{t.blockActive}</span>
                  </label>
                </div>
                <Select
                  value={draft.condition.blockId}
                  onChange={(id) => {
                    const def = catalogById.get(id);
                    setDraft({
                      ...draft,
                      condition: {
                        ...draft.condition,
                        blockId: id,
                        gameId: "hornhoof-ship",
                        threshold: def?.supportsThreshold ? (def.defaultThreshold ?? 1) : undefined,
                      },
                    });
                  }}
                  options={conditionOptions}
                  aria-label={t.conditionSlot}
                  disabled={!canEdit}
                />
                {activeConditionDef?.supportsThreshold && (
                  <label className={styles.checkRow}>
                    <span>{t.thresholdLabel}</span>
                    <input
                      type="number"
                      className={styles.thresholdInput}
                      min={0}
                      max={100000}
                      disabled={!canEdit}
                      value={draft.condition.threshold ?? activeConditionDef.defaultThreshold ?? 1}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          condition: {
                            ...draft.condition,
                            threshold: Math.max(0, Number(e.currentTarget.value) || 0),
                          },
                        })
                      }
                    />
                  </label>
                )}
              </div>

              <div className={styles.slotCard}>
                <div className={styles.slotHeader}>
                  <span>{t.actionSlot}</span>
                  <label className={styles.checkRow}>
                    <input
                      type="checkbox"
                      checked={draft.action.enabled}
                      disabled={!canEdit}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          action: { ...draft.action, enabled: e.currentTarget.checked },
                        })
                      }
                    />
                    <span>{t.blockActive}</span>
                  </label>
                </div>
                <Select
                  value={draft.action.blockId}
                  onChange={(id) =>
                    setDraft({
                      ...draft,
                      action: { ...draft.action, blockId: id, gameId: "hornhoof-ship" },
                    })
                  }
                  options={actionOptions}
                  aria-label={t.actionSlot}
                  disabled={!canEdit}
                />
              </div>
            </div>

            <div className={styles.constraintList}>
              <span className={styles.slotHeader}>{t.constraintsSlot}</span>
              {blocksByKind.constraint.map((block) => {
                const selected = draft.constraints.find((c) => c.blockId === block.id);
                return (
                  <div key={block.id} className={styles.constraintItem}>
                    <label className={styles.checkRow}>
                      <input
                        type="checkbox"
                        checked={Boolean(selected)}
                        disabled={!canEdit}
                        onChange={() => toggleConstraint(block)}
                      />
                      <span className={styles.constraintText}>
                        <strong>{pickText(block.title, language)}</strong>
                        <small>{pickText(block.instruction, language)}</small>
                      </span>
                    </label>
                    {selected && (
                      <div className={styles.cardMeta}>
                        {block.supportsThreshold && (
                          <input
                            type="number"
                            className={styles.thresholdInput}
                            aria-label={`${pickText(block.title, language)} · ${t.thresholdLabel}`}
                            min={0}
                            max={100000}
                            disabled={!canEdit}
                            value={selected.threshold ?? block.defaultThreshold ?? 3}
                            onChange={(e) => {
                              const nextVal = Math.max(0, Number(e.currentTarget.value) || 0);
                              setDraft({
                                ...draft,
                                constraints: draft.constraints.map((c) =>
                                  c.blockId === block.id ? { ...c, threshold: nextVal } : c,
                                ),
                              });
                            }}
                          />
                        )}
                        <label className={styles.checkRow}>
                          <input
                            type="checkbox"
                            checked={selected.enabled}
                            disabled={!canEdit}
                            onChange={(e) => {
                              const nextEnabled = e.currentTarget.checked;
                              setDraft({
                                ...draft,
                                constraints: draft.constraints.map((c) =>
                                  c.blockId === block.id ? { ...c, enabled: nextEnabled } : c,
                                ),
                              });
                            }}
                          />
                          <span>{t.blockActive}</span>
                        </label>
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
                      onChange={(e) => {
                        const val = e.currentTarget.value;
                        setDraft({
                          ...draft,
                          instructionBlocks: draft.instructionBlocks.map((item, i) =>
                            i === idx ? { ...item, title: val } : item,
                          ),
                        });
                      }}
                    />
                    <label className={styles.checkRow}>
                      <input
                        type="checkbox"
                        checked={ib.enabled}
                        disabled={!canEdit}
                        onChange={(e) => {
                          const checked = e.currentTarget.checked;
                          setDraft({
                            ...draft,
                            instructionBlocks: draft.instructionBlocks.map((item, i) =>
                              i === idx ? { ...item, enabled: checked } : item,
                            ),
                          });
                        }}
                      />
                      <span>{t.blockActive}</span>
                    </label>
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
                    onChange={(e) => {
                      const val = e.currentTarget.value;
                      setDraft({
                        ...draft,
                        instructionBlocks: draft.instructionBlocks.map((item, i) =>
                          i === idx ? { ...item, text: val } : item,
                        ),
                      });
                    }}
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
            <p className={styles.hint}>{t.simulatorHint}</p>

            <div className={styles.simGrid}>
              <div className={styles.slotCard}>
                <span className={styles.slotHeader}>{t.simSignal}</span>
                <Select
                  value={evalInput.signalId}
                  onChange={(val) => setEvalInput({ ...evalInput, signalId: val })}
                  options={signalOptions}
                  aria-label={t.simSignal}
                />
              </div>
              <Field
                label={t.simSeverity}
                type="number"
                min={1}
                max={5}
                value={evalInput.severity}
                onChange={(e) =>
                  setEvalInput({
                    ...evalInput,
                    severity: Math.min(5, Math.max(1, Number(e.currentTarget.value) || 1)),
                  })
                }
              />
              <Field
                label={t.simBlockedCount}
                type="number"
                min={0}
                value={evalInput.blockedCount}
                onChange={(e) =>
                  setEvalInput({ ...evalInput, blockedCount: Math.max(0, Number(e.currentTarget.value) || 0) })
                }
              />
              <Field
                label={t.simOverdueDays}
                type="number"
                min={0}
                value={evalInput.overdueDays}
                onChange={(e) =>
                  setEvalInput({ ...evalInput, overdueDays: Math.max(0, Number(e.currentTarget.value) || 0) })
                }
              />
              <Field
                label={t.simMaterials}
                type="number"
                min={0}
                value={evalInput.materials}
                onChange={(e) =>
                  setEvalInput({ ...evalInput, materials: Math.max(0, Number(e.currentTarget.value) || 0) })
                }
              />
              <Field
                label={t.simRequestedItems}
                type="number"
                min={1}
                value={evalInput.requestedItems}
                onChange={(e) =>
                  setEvalInput({ ...evalInput, requestedItems: Math.max(1, Number(e.currentTarget.value) || 1) })
                }
              />
            </div>

            <Field
              label={t.simContextNote}
              value={evalInput.contextNote}
              placeholder={t.simContextPlaceholder}
              onChange={(e) => setEvalInput({ ...evalInput, contextNote: e.currentTarget.value })}
            />

            <div className={styles.simChecks}>
              <label className={styles.checkRow}>
                <input
                  type="checkbox"
                  checked={evalInput.paused}
                  onChange={(e) => setEvalInput({ ...evalInput, paused: e.currentTarget.checked })}
                />
                <span>{t.simPaused}</span>
              </label>
              <label className={styles.checkRow}>
                <input
                  type="checkbox"
                  checked={evalInput.goalConfirmed}
                  onChange={(e) => setEvalInput({ ...evalInput, goalConfirmed: e.currentTarget.checked })}
                />
                <span>{t.simGoalConfirmed}</span>
              </label>
              <label className={styles.checkRow}>
                <input
                  type="checkbox"
                  checked={evalInput.hasEvidence}
                  onChange={(e) => setEvalInput({ ...evalInput, hasEvidence: e.currentTarget.checked })}
                />
                <span>{t.simHasEvidence}</span>
              </label>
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
                    {evalReport.requiresCaptainApproval && <Badge>{t.captainApprovalBadge}</Badge>}
                    {evalReport.rosterLocked && <Badge>{t.rosterLockedBadge}</Badge>}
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
