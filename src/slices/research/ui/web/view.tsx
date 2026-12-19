import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Play,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
  Wrench,
} from "lucide-react";
import { Badge, Button, CutFrame, Field, Notice, Select } from "#controls";
import { useCopy } from "#locale";
import type { Directory, Feature } from "@contract";
import {
  addArchiveItem,
  createBrief,
  deleteArchiveItem,
  deleteBrief,
  fetchResearchState,
  removeLiveTool,
  runBrief,
  saveLiveTool,
  updateBrief,
  type BriefDraftInput,
  type ResearchBrief,
  type ResearchMode,
  type ResearchReport,
  type ResearchState,
} from "./client";
import { researchCopy } from "./labels";
import s from "./research.module.css";

type Tab = "briefs" | "archive" | "tool";

export type ResearchViewProps = Partial<Feature> & {
  directory?: Directory;
  initialAnalystId?: string;
  initialState?: ResearchState;
  paused?: boolean;
  owner?: boolean;
};

function defaultDeadline(): string {
  const date = new Date(Date.now() + 7 * 24 * 60 * 60 * 1000);
  const y = date.getUTCFullYear();
  const m = String(date.getUTCMonth() + 1).padStart(2, "0");
  const d = String(date.getUTCDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

function defaultToday(): string {
  const date = new Date();
  const y = date.getUTCFullYear();
  const m = String(date.getUTCMonth() + 1).padStart(2, "0");
  const d = String(date.getUTCDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

function blankBriefDraft(analystId: string | null): BriefDraftInput {
  return {
    topic: "",
    analystId,
    deadline: defaultDeadline(),
    sourceLimit: 5,
    mode: "marked-archive",
    readConsent: false,
  };
}

function safeHref(url: string): string | undefined {
  const trimmed = url.trim();
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("https://") || lower.startsWith("http://")) {
    return trimmed;
  }
  return undefined;
}

export default function ResearchView({
  directory,
  initialAnalystId,
  initialState,
  paused = false,
  owner = true,
}: ResearchViewProps) {
  const t = useCopy(researchCopy);
  const [state, setState] = useState<ResearchState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const agents = useMemo(() => {
    if (state?.hiredAnalysts) {
      return state.hiredAnalysts.map((a) => ({ id: a.id, name: a.name, role: a.role }));
    }
    const members = directory?.members ?? [];
    return members
      .filter((m) => m.kind === "agent")
      .map((m) => ({ id: m.id, name: m.name, role: m.role }));
  }, [state, directory]);

  const defaultAnalystId = useMemo(() => {
    if (initialAnalystId && agents.some((a) => a.id === initialAnalystId)) {
      return initialAnalystId;
    }
    return agents[0]?.id ?? null;
  }, [agents, initialAnalystId]);

  const [tab, setTab] = useState<Tab>("briefs");
  const rightPaneRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    rightPaneRef.current?.scrollTo?.({ top: 0 });
  }, [tab]);
  const [query, setQuery] = useState("");
  const [analystFilter, setAnalystFilter] = useState<string>(
    initialAnalystId && agents.some((a) => a.id === initialAnalystId) ? initialAnalystId : "all",
  );

  const [selectedBriefId, setSelectedBriefId] = useState<string | null>(
    initialState?.briefs[0]?.id ?? null,
  );
  const [editingBriefId, setEditingBriefId] = useState<string | null>(null);
  const [draft, setDraft] = useState<BriefDraftInput>(() => blankBriefDraft(defaultAnalystId));

  // Live tool form state
  const [toolName, setToolName] = useState(initialState?.liveTool?.name ?? "");
  const [toolEndpoint, setToolEndpoint] = useState(initialState?.liveTool?.endpoint ?? "");
  const [toolEnabled, setToolEnabled] = useState(initialState?.liveTool?.enabled ?? true);

  // Custom archive form state
  const [clipTitle, setClipTitle] = useState("");
  const [clipUrl, setClipUrl] = useState("");
  const [clipPublisher, setClipPublisher] = useState("");
  const [clipDate, setClipDate] = useState(() => defaultToday());
  const [clipBody, setClipBody] = useState("");
  const [clipTags, setClipTags] = useState("");
  const [clipWireId, setClipWireId] = useState("");

  const syncFromState = useCallback((next: ResearchState) => {
    setState(next);
    if (next.liveTool) {
      setToolName(next.liveTool.name);
      setToolEndpoint(next.liveTool.endpoint);
      setToolEnabled(next.liveTool.enabled);
    } else {
      setToolName("");
      setToolEndpoint("");
      setToolEnabled(true);
    }
    setSelectedBriefId((prev) => {
      if (prev && next.briefs.some((b) => b.id === prev)) return prev;
      return next.briefs[0]?.id ?? null;
    });
  }, []);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setError(null);
      try {
        const next = await fetchResearchState(signal);
        syncFromState(next);
      } catch (err) {
        if ((err as { name?: string })?.name === "AbortError") return;
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setLoading(false);
      }
    },
    [syncFromState],
  );

  useEffect(() => {
    if (editingBriefId) return;
    setDraft((prev) => {
      if (prev.analystId && agents.some((a) => a.id === prev.analystId)) return prev;
      const nextAnalyst = defaultAnalystId;
      if (prev.analystId === nextAnalyst) return prev;
      return { ...prev, analystId: nextAnalyst };
    });
  }, [agents, defaultAnalystId, editingBriefId]);

  useEffect(() => {
    if (initialState) return;
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [initialState, load]);

  const canWrite = owner && !paused;

  const isBriefRunnable = useCallback(
    (brief: ResearchBrief) => {
      if (!brief.analystId) return false;
      if (brief.analystStatus) return brief.analystStatus === "active";
      return agents.some((a) => a.id === brief.analystId);
    },
    [agents],
  );

  const analystLabel = useCallback(
    (analystId: string | null, brief?: ResearchBrief) => {
      if (!analystId) return t.unassignedBrief;
      if (brief?.analystStatus === "departed") return t.departedAgent(analystId);
      const found = agents.find((a) => a.id === analystId);
      if (found) return found.name;
      if (brief?.analystName && brief.analystStatus === "active") return brief.analystName;
      return t.departedAgent(analystId);
    },
    [agents, t],
  );

  const analystOptions = useMemo(() => {
    const base = [{ value: "", label: t.unassignedBrief }];
    for (const a of agents) {
      base.push({ value: a.id, label: `${a.name} · ${a.role}` });
    }
    if (draft.analystId && !agents.some((a) => a.id === draft.analystId)) {
      base.push({ value: draft.analystId, label: t.departedAgent(draft.analystId) });
    }
    return base;
  }, [agents, draft.analystId, t]);

  const filterAnalystOptions = useMemo(() => {
    const base = [
      { value: "all", label: t.allAnalysts },
      { value: "__unassigned__", label: t.unassignedBrief },
    ];
    for (const a of agents) {
      base.push({ value: a.id, label: a.name });
    }
    return base;
  }, [agents, t]);

  const modeOptions = useMemo(
    () => [
      { value: "marked-archive", label: t.modeMarkedArchive },
      { value: "live-search", label: t.modeLiveSearch },
    ],
    [t],
  );

  const filteredBriefs = useMemo(() => {
    const all = state?.briefs ?? [];
    const q = query.trim().toLowerCase();
    return all.filter((b) => {
      if (analystFilter === "__unassigned__" && b.analystId !== null) return false;
      if (analystFilter !== "all" && analystFilter !== "__unassigned__" && b.analystId !== analystFilter) {
        return false;
      }
      if (!q) return true;
      return (
        b.topic.toLowerCase().includes(q) ||
        b.deadline.toLowerCase().includes(q) ||
        analystLabel(b.analystId).toLowerCase().includes(q)
      );
    });
  }, [state, query, analystFilter, analystLabel]);

  const filteredArchive = useMemo(() => {
    const all = state?.archive ?? [];
    const q = query.trim().toLowerCase();
    if (!q) return all;
    return all.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.publisher.toLowerCase().includes(q) ||
        item.body.toLowerCase().includes(q) ||
        item.tags.some((tag) => tag.toLowerCase().includes(q)),
    );
  }, [state, query]);

  const selectedBrief: ResearchBrief | null = useMemo(() => {
    if (!state) return null;
    return state.briefs.find((b) => b.id === selectedBriefId) ?? null;
  }, [state, selectedBriefId]);

  const startNewBrief = () => {
    setEditingBriefId(null);
    setDraft(blankBriefDraft(defaultAnalystId));
    setTab("briefs");
    setError(null);
    setNotice(null);
  };

  const startEditBrief = (brief: ResearchBrief) => {
    setSelectedBriefId(brief.id);
    setEditingBriefId(brief.id);
    setDraft({
      topic: brief.topic,
      analystId: brief.analystId,
      deadline: brief.deadline,
      sourceLimit: brief.sourceLimit,
      mode: brief.mode,
      readConsent: brief.readConsent,
    });
    setTab("briefs");
    setError(null);
    setNotice(null);
  };

  const handleSaveBrief = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const payload: BriefDraftInput = {
        ...draft,
        topic: draft.topic.trim(),
        deadline: draft.deadline.trim(),
        sourceLimit: Math.max(1, Math.min(20, Math.round(Number(draft.sourceLimit) || 1))),
      };
      const res = editingBriefId
        ? await updateBrief(editingBriefId, payload, state.revision)
        : await createBrief(payload, state.revision);
      syncFromState(res.state);
      setSelectedBriefId(res.brief.id);
      setEditingBriefId(res.brief.id);
      setNotice(t.savedBrief);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteBrief = async (id: string) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await deleteBrief(id, state.revision);
      syncFromState(res.state);
      if (editingBriefId === id) {
        setEditingBriefId(null);
        setDraft(blankBriefDraft(defaultAnalystId));
      }
      setNotice(t.deletedBrief);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRunBrief = async (brief: ResearchBrief) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const useDraftOverrides = editingBriefId === brief.id;
      const mode: ResearchMode = useDraftOverrides ? draft.mode : brief.mode;
      const readConsent = useDraftOverrides ? draft.readConsent : brief.readConsent;
      const res = await runBrief(brief.id, {
        mode,
        readConsent,
        expectedRevision: state.revision,
      });
      syncFromState(res.state);
      setSelectedBriefId(res.brief.id);
      setNotice(t.reportReady);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSaveTool = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await saveLiveTool(
        { name: toolName.trim(), endpoint: toolEndpoint.trim(), enabled: toolEnabled },
        state.revision,
      );
      syncFromState(res.state);
      setNotice(t.toolSaved);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveTool = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await removeLiveTool(state.revision);
      syncFromState(res.state);
      setNotice(t.toolRemoved);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleAddArchive = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const tags = clipTags
        .split(",")
        .map((x) => x.trim())
        .filter(Boolean);
      const res = await addArchiveItem(
        {
          title: clipTitle.trim(),
          url: clipUrl.trim(),
          publisher: clipPublisher.trim(),
          publishedAt: clipDate.trim(),
          body: clipBody.trim(),
          tags,
          wireId: clipWireId.trim() || null,
        },
        state.revision,
      );
      syncFromState(res.state);
      setClipTitle("");
      setClipUrl("");
      setClipPublisher("");
      setClipBody("");
      setClipTags("");
      setClipWireId("");
      setNotice(t.archiveAdded);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteArchive = async (id: string) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await deleteArchiveItem(id);
      syncFromState(res.state);
      setNotice(t.archiveDeleted);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const renderReport = (report: ResearchReport) => {
    return (
      <CutFrame as="section" className={s.card} aria-label={t.reportTitle}>
        <div className={s.cardHead}>
          <h3 className={s.cardTitle}>{t.reportTitle}</h3>
          <div className={s.badges}>
            <Badge>
              {report.archiveMarked
                ? t.originMarkedArchive
                : t.originLiveSearch(report.toolName ?? "Tool")}
            </Badge>
            <Badge>{t.safetyReadOnly}</Badge>
          </div>
        </div>

        <p className={s.excerpt}>{report.summary}</p>

        <div className={s.statsGrid}>
          <div className={s.statTile}>
            <span className={s.statLabel}>{t.statScanned}</span>
            <span className={s.statValue}>{report.scannedCount}</span>
          </div>
          <div className={s.statTile}>
            <span className={s.statLabel}>{t.statIndependent}</span>
            <span className={s.statValue}>{report.independentCount}</span>
          </div>
          <div className={s.statTile}>
            <span className={s.statLabel}>{t.statDuplicates}</span>
            <span className={s.statValue}>{report.duplicateCount}</span>
          </div>
          <div className={s.statTile}>
            <span className={s.statLabel}>{t.statDiscrepancies}</span>
            <span className={s.statValue}>{report.discrepancies.length}</span>
          </div>
          <div className={s.statTile}>
            <span className={s.statLabel}>{t.statSanitized}</span>
            <span className={s.statValue}>{report.safety.sanitizedCount}</span>
          </div>
        </div>

        <div className={s.confirmationBox} data-level={report.confirmationLevel}>
          <div className={s.cardHead}>
            <strong className={s.sectionTitle}>{t.confirmationHeading}</strong>
            <Badge>{t.confirmationLabel(report.confirmationLevel)}</Badge>
          </div>
          <p className={s.excerpt}>{report.confirmationReason}</p>
        </div>

        <h4 className={s.sectionTitle}>{t.discrepanciesTitle(report.discrepancies.length)}</h4>
        {report.discrepancies.length === 0 ? (
          <p className={s.hint}>{t.noDiscrepancies}</p>
        ) : (
          report.discrepancies.map((d, idx) => (
            <div key={`${d.kind}-${d.subject}-${idx}`} className={s.discrepancyCard}>
              <div className={s.cardHead}>
                <strong className={s.cardTitle}>{t.discrepancyKindLabel(d.kind)}</strong>
                <Badge>{d.subject}</Badge>
              </div>
              <p className={s.excerpt}>{d.summary}</p>
              <ul className={s.citationList}>
                {d.citations.map((c, ci) => (
                  <li key={`${c.sourceId}-${ci}`}>
                    <strong>{c.publisher}</strong> ({c.publishedAt}): {c.claim} —{" "}
                    {safeHref(c.url) ? (
                      <a
                        className={s.sourceLink}
                        href={safeHref(c.url)}
                        target="_blank"
                        rel="noopener noreferrer"
                      >
                        {c.url}
                      </a>
                    ) : (
                      <span>{c.url}</span>
                    )}
                  </li>
                ))}
              </ul>
            </div>
          ))
        )}

        {report.sanitizedDirectives.length > 0 && (
          <>
            <h4 className={s.sectionTitle}>
              {t.sanitizedTitle(report.sanitizedDirectives.length)}
            </h4>
            <div className={s.sanitizedCard}>
              <p className={s.excerpt}>{t.sanitizedNote}</p>
              <ul className={s.citationList}>
                {report.sanitizedDirectives.map((dir, idx) => (
                  <li key={`${dir.sourceId}-${idx}`}>
                    <strong>{dir.publisher}</strong> [{dir.pattern}]:{" "}
                    <span className={s.codeText}>{dir.redactedSnippet}</span>
                  </li>
                ))}
              </ul>
            </div>
          </>
        )}

        <h4 className={s.sectionTitle}>{t.sourcesTitle(report.sources.length)}</h4>
        {report.sources.length === 0 ? (
          <div className={s.empty}>{t.noSourcesFound}</div>
        ) : (
          report.sources.map((src) => (
            <article key={src.id} className={s.sourceCard}>
              <div className={s.cardHead}>
                <h5 className={s.cardTitle}>{src.title}</h5>
                <Badge>{src.publishedAt}</Badge>
              </div>
              <div className={s.metaRow}>
                <span>{src.publisher}</span>
                {safeHref(src.url) ? (
                  <a
                    className={s.sourceLink}
                    href={safeHref(src.url)}
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    {src.url}
                  </a>
                ) : (
                  <span>{src.url}</span>
                )}
              </div>
              <p className={s.excerpt}>{src.excerpt}</p>
              {src.duplicateCopies.length > 0 && (
                <div className={s.duplicateBox}>
                  <strong>{t.duplicatesCollapsed(src.duplicateCopies.length)}</strong>
                  {src.duplicateCopies.map((dup) => (
                    <div key={dup.id}>
                      <span>
                        {dup.publisher} ({dup.publishedAt}) · {dup.reason} —{" "}
                      </span>
                      {safeHref(dup.url) ? (
                        <a
                          className={s.sourceLink}
                          href={safeHref(dup.url)}
                          target="_blank"
                          rel="noopener noreferrer"
                        >
                          {dup.url}
                        </a>
                      ) : (
                        <span>{dup.url}</span>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </article>
          ))
        )}

        <div className={s.metaRow}>
          <span className={s.codeText}>
            {t.fingerprintLabel}: {report.fingerprint}
          </span>
          <span>{t.deadlineMeta(report.deadline)}</span>
          <span>{t.limitMeta(report.sourceLimit)}</span>
        </div>
      </CutFrame>
    );
  };

  return (
    <div className={s.shell}>
      <header className={s.header}>
        <div className={s.headerText}>
          <h2>{t.title}</h2>
          <p>{t.subtitle}</p>
        </div>
        <div className={s.headerActions}>
          {canWrite && (
            <Button variant="primary" onClick={startNewBrief} disabled={busy}>
              <Plus size={16} aria-hidden />
              {t.newBrief}
            </Button>
          )}
          <Button
            variant="ghost"
            onClick={() => void load()}
            disabled={loading || busy}
            aria-label={t.refresh}
          >
            <RefreshCw size={16} aria-hidden />
          </Button>
        </div>
      </header>

      {paused && <Notice error>{t.pausedNotice}</Notice>}
      {!owner && <Notice>{t.readOnlyOwnerNotice}</Notice>}
      {agents.length === 0 && <Notice>{t.noAgentsNotice}</Notice>}
      {error && (
        <Notice error>
          <span>{error}</span>
          <Button variant="ghost" onClick={() => void load()}>
            {t.retry}
          </Button>
        </Notice>
      )}
      {notice && <Notice>{notice}</Notice>}

      <div className={s.toolbar}>
        <div className={s.searchWrap}>
          <Search aria-hidden />
          <input
            type="search"
            className={s.searchInput}
            placeholder={t.searchPlaceholder}
            aria-label={t.searchPlaceholder}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <Select
          value={analystFilter}
          onChange={setAnalystFilter}
          options={filterAnalystOptions}
          aria-label={t.fieldAnalyst}
        />
      </div>

      <div className={s.tabs} role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "briefs"}
          data-active={tab === "briefs"}
          className={s.tab}
          onClick={() => setTab("briefs")}
        >
          {t.tabBriefs(state?.briefs.length ?? 0)}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "archive"}
          data-active={tab === "archive"}
          className={s.tab}
          onClick={() => setTab("archive")}
        >
          {t.tabArchive(state?.archiveCount ?? 0)}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "tool"}
          data-active={tab === "tool"}
          className={s.tab}
          onClick={() => setTab("tool")}
        >
          {t.tabTool}
        </button>
      </div>

      {loading && !state ? (
        <div className={s.empty}>{t.loading}</div>
      ) : (
        <div className={s.workspace}>
          <div className={s.pane}>
            {tab === "briefs" && (
              <>
                {filteredBriefs.length === 0 ? (
                  <div className={s.empty}>{t.emptyBriefs}</div>
                ) : (
                  filteredBriefs.map((brief) => {
                    const selected = brief.id === selectedBriefId;
                    return (
                      <CutFrame
                        key={brief.id}
                        as="article"
                        className={s.card}
                        data-selected={selected}
                      >
                        <div className={s.cardHead}>
                          <h3 className={s.cardTitle}>{brief.topic}</h3>
                          <div className={s.badges}>
                            <Badge>
                              {brief.status === "completed" ? t.statusCompleted : t.statusDraft}
                            </Badge>
                            <Badge>{t.modeLabel(brief.mode)}</Badge>
                            {brief.lastReport && (
                              <Badge>
                                {t.confirmationLabel(brief.lastReport.confirmationLevel)}
                              </Badge>
                            )}
                          </div>
                        </div>
        <div className={s.metaRow}>
          <span>{analystLabel(brief.analystId, brief)}</span>
          <span>{t.deadlineMeta(brief.deadline)}</span>
          <span>{t.limitMeta(brief.sourceLimit)}</span>
        </div>
        {brief.lastDelivery && (
          <div className={s.badges}>
            <Badge>{t.deliveredBadge(brief.lastDelivery.recipientName)}</Badge>
            {brief.lastDelivery.deduplicated && <Badge>{t.deduplicatedBadge}</Badge>}
          </div>
        )}
        {brief.analystStatus === "departed" && <p className={s.hint}>{t.departedHint}</p>}
        {!brief.analystId && <p className={s.hint}>{t.assignRequiredHint}</p>}
        <div className={s.actionsRow}>
          <Button
            variant="primary"
            onClick={() => void handleRunBrief(brief)}
            disabled={!canWrite || busy || !isBriefRunnable(brief)}
          >
            <Play size={14} aria-hidden />
            {busy && selected ? t.running : t.runCheck}
          </Button>
                          <Button
                            variant="secondary"
                            onClick={() => startEditBrief(brief)}
                            disabled={busy}
                          >
                            {t.editBrief}
                          </Button>
                          {canWrite && (
                            <Button
                              variant="danger"
                              onClick={() => void handleDeleteBrief(brief.id)}
                              disabled={busy}
                            >
                              <Trash2 size={14} aria-hidden />
                              {t.deleteBrief}
                            </Button>
                          )}
                        </div>
                      </CutFrame>
                    );
                  })
                )}
              </>
            )}

            {tab === "archive" && (
              <>
                <Notice>
                  <Archive size={15} aria-hidden /> {t.archiveBanner}
                </Notice>
                {filteredArchive.map((item) => (
                  <CutFrame key={item.id} as="article" className={s.card}>
                    <div className={s.cardHead}>
                      <h3 className={s.cardTitle}>{item.title}</h3>
                      <div className={s.badges}>
                        <Badge>
                          {item.builtIn ? t.archiveBuiltInBadge : t.archiveCustomBadge}
                        </Badge>
                        <Badge>{item.publishedAt}</Badge>
                      </div>
                    </div>
                    <div className={s.metaRow}>
                      <span>{item.publisher}</span>
                      <span className={s.codeText}>{item.url}</span>
                    </div>
                    <p className={s.excerpt}>{item.body}</p>
                    {!item.builtIn && canWrite && (
                      <div className={s.actionsRow}>
                        <Button
                          variant="danger"
                          onClick={() => void handleDeleteArchive(item.id)}
                          disabled={busy}
                        >
                          <Trash2 size={14} aria-hidden />
                          {t.deleteClipButton}
                        </Button>
                      </div>
                    )}
                  </CutFrame>
                ))}
              </>
            )}

            {tab === "tool" && (
              <CutFrame as="section" className={s.card}>
                <div className={s.cardHead}>
                  <h3 className={s.cardTitle}>
                    <Wrench size={15} aria-hidden /> {t.toolTitle}
                  </h3>
                  {state?.liveTool ? (
                    <Badge>
                      {state.liveTool.enabled ? t.toolEnabledBadge : t.toolDisabledBadge}
                    </Badge>
                  ) : (
                    <Badge>{t.toolDisabledBadge}</Badge>
                  )}
                </div>
                <p className={s.hint}>
                  {state?.liveTool
                    ? t.toolConnected(state.liveTool.name)
                    : t.toolNotConnected}
                </p>
                <div className={s.formGrid}>
                  <div className={s.fullSpan}>
                    <Field
                      label={t.fieldToolName}
                      type="text"
                      value={toolName}
                      onChange={(e) => setToolName(e.target.value)}
                      placeholder="Open Source Feed"
                      disabled={!canWrite || busy}
                    />
                  </div>
                  <div className={s.fullSpan}>
                    <Field
                      label={t.fieldToolEndpoint}
                      type="url"
                      value={toolEndpoint}
                      onChange={(e) => setToolEndpoint(e.target.value)}
                      placeholder="https://search.example.org/readonly"
                      disabled={!canWrite || busy}
                    />
                  </div>
                </div>
                <p className={s.hint}>{t.toolEndpointHint}</p>
                <label className={s.checkRow}>
                  <input
                    type="checkbox"
                    checked={toolEnabled}
                    onChange={(e) => setToolEnabled(e.target.checked)}
                    disabled={!canWrite || busy}
                  />
                  <span>{t.toolEnabledLabel}</span>
                </label>
                {canWrite && (
                  <div className={s.actionsRow}>
                    <Button
                      variant="primary"
                      onClick={() => void handleSaveTool()}
                      disabled={busy || !toolName.trim() || !toolEndpoint.trim()}
                    >
                      {t.saveToolButton}
                    </Button>
                    {state?.liveTool && (
                      <Button
                        variant="danger"
                        onClick={() => void handleRemoveTool()}
                        disabled={busy}
                      >
                        {t.disconnectToolButton}
                      </Button>
                    )}
                  </div>
                )}
              </CutFrame>
            )}
          </div>

          <div className={s.pane} ref={rightPaneRef}>
            {tab === "archive" && canWrite ? (
              <CutFrame as="section" className={s.card}>
                <h3 className={s.cardTitle}>{t.addArchiveTitle}</h3>
                <div className={s.formGrid}>
                  <div className={s.fullSpan}>
                    <Field
                      label={t.fieldClipTitle}
                      type="text"
                      value={clipTitle}
                      onChange={(e) => setClipTitle(e.target.value)}
                      disabled={busy}
                    />
                  </div>
                  <div className={s.fullSpan}>
                    <Field
                      label={t.fieldClipUrl}
                      type="url"
                      value={clipUrl}
                      onChange={(e) => setClipUrl(e.target.value)}
                      placeholder="https://archive.example.org/note-1"
                      disabled={busy}
                    />
                  </div>
                  <Field
                    label={t.fieldClipPublisher}
                    type="text"
                    value={clipPublisher}
                    onChange={(e) => setClipPublisher(e.target.value)}
                    disabled={busy}
                  />
                  <Field
                    label={t.fieldClipDate}
                    type="text"
                    value={clipDate}
                    onChange={(e) => setClipDate(e.target.value)}
                    placeholder="2026-12-16"
                    disabled={busy}
                  />
                  <Field
                    label={t.fieldClipTags}
                    type="text"
                    value={clipTags}
                    onChange={(e) => setClipTags(e.target.value)}
                    placeholder="relay, thermal"
                    disabled={busy}
                  />
                  <Field
                    label={t.fieldClipWireId}
                    type="text"
                    value={clipWireId}
                    onChange={(e) => setClipWireId(e.target.value)}
                    disabled={busy}
                  />
                  <label className={`${s.fieldBox} ${s.fullSpan}`}>
                    <span>{t.fieldClipBody}</span>
                    <textarea
                      className={s.textarea}
                      value={clipBody}
                      onChange={(e) => setClipBody(e.target.value)}
                      disabled={busy}
                    />
                  </label>
                </div>
                <div className={s.actionsRow}>
                  <Button
                    variant="primary"
                    onClick={() => void handleAddArchive()}
                    disabled={
                      busy ||
                      !clipTitle.trim() ||
                      !clipUrl.trim() ||
                      !clipPublisher.trim() ||
                      !clipBody.trim()
                    }
                  >
                    <Plus size={15} aria-hidden />
                    {t.addClipButton}
                  </Button>
                </div>
              </CutFrame>
            ) : (
              <>
                <CutFrame as="section" className={s.card}>
                  <div className={s.cardHead}>
                    <h3 className={s.cardTitle}>
                      {editingBriefId ? t.editBriefTitle : t.createBriefTitle}
                    </h3>
                    <Badge>
                      <ShieldCheck size={12} aria-hidden /> {t.safetyReadOnly}
                    </Badge>
                  </div>
                  <div className={s.formGrid}>
                    <div className={s.fullSpan}>
                      <Field
                        label={t.fieldTopic}
                        type="text"
                        value={draft.topic}
                        onChange={(e) => setDraft((d) => ({ ...d, topic: e.target.value }))}
                        placeholder={t.topicPlaceholder}
                        disabled={!canWrite || busy}
                      />
                    </div>
                    <label className={s.fieldBox}>
                      <span>{t.fieldAnalyst}</span>
                      <Select
                        aria-label={t.fieldAnalyst}
                        value={draft.analystId ?? ""}
                        onChange={(val) =>
                          setDraft((d) => ({ ...d, analystId: val ? val : null }))
                        }
                        options={analystOptions}
                        disabled={!canWrite || busy}
                      />
                    </label>
                    <Field
                      label={t.fieldDeadline}
                      type="text"
                      value={draft.deadline}
                      onChange={(e) => setDraft((d) => ({ ...d, deadline: e.target.value }))}
                      placeholder="2026-12-28"
                      disabled={!canWrite || busy}
                    />
                    <Field
                      label={t.fieldSourceLimit}
                      type="number"
                      min={1}
                      max={20}
                      value={draft.sourceLimit}
                      onChange={(e) =>
                        setDraft((d) => ({
                          ...d,
                          sourceLimit: Number(e.target.value) || 1,
                        }))
                      }
                      disabled={!canWrite || busy}
                    />
                    <label className={s.fieldBox}>
                      <span>{t.fieldMode}</span>
                      <Select
                        aria-label={t.fieldMode}
                        value={draft.mode}
                        onChange={(val) =>
                          setDraft((d) => ({ ...d, mode: val as ResearchMode }))
                        }
                        options={modeOptions}
                        disabled={!canWrite || busy}
                      />
                    </label>
                  </div>

                  <label className={s.checkRow}>
                    <input
                      type="checkbox"
                      checked={draft.readConsent}
                      onChange={(e) =>
                        setDraft((d) => ({ ...d, readConsent: e.target.checked }))
                      }
                      disabled={!canWrite || busy}
                    />
                    <span>{t.readConsentLabel}</span>
                  </label>

                  {draft.mode === "live-search" &&
                    (!state?.liveTool?.enabled || !draft.readConsent) && (
                      <p className={s.hint}>
                        <AlertTriangle size={13} aria-hidden /> {t.liveRequirementsHint}
                      </p>
                    )}

                  {canWrite && (
                    <div className={s.actionsRow}>
                      <Button
                        variant="primary"
                        onClick={() => void handleSaveBrief()}
                        disabled={busy || !draft.topic.trim() || !draft.deadline.trim()}
                      >
                        {busy ? t.saving : t.saveBrief}
                      </Button>
                      {selectedBrief && editingBriefId === selectedBrief.id && (
                        <Button
                          variant="secondary"
                          onClick={() => void handleRunBrief(selectedBrief)}
                          disabled={busy || !isBriefRunnable(selectedBrief)}
                        >
                          <Play size={14} aria-hidden />
                          {busy ? t.running : t.runCheck}
                        </Button>
                      )}
                    </div>
                  )}
                </CutFrame>

                {selectedBrief?.lastDelivery && (
                  <Notice>
                    {t.deliverySummary(
                      selectedBrief.lastDelivery.recipientName,
                      selectedBrief.lastDelivery.letterId,
                      selectedBrief.lastDelivery.topic,
                      selectedBrief.lastDelivery.deadline,
                      selectedBrief.lastDelivery.sourceLimit,
                    )}
                  </Notice>
                )}

                {selectedBrief?.lastReport ? (
                  renderReport(selectedBrief.lastReport)
                ) : (
                  <div className={s.empty}>{t.noReportYet}</div>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
