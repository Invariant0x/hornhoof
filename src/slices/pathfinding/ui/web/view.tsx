import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Compass,
  Navigation,
  RefreshCw,
  Telescope,
} from "lucide-react";
import { Badge, Button, CutFrame, Field, Notice, Select } from "#controls";
import { useCopy } from "#locale";
import type { Directory, Feature } from "@contract";
import {
  decideCourseFork,
  fetchPathfindingState,
  runRouteScout,
  setRouteScout,
  type PathfindingState,
  type RouteBranch,
} from "./client";
import { formatFlightClock, pathfindingCopy } from "./labels";
import s from "./pathfinding.module.css";

type Tab = "fork" | "history" | "log";

export type PathfindingViewProps = Partial<Feature> & {
  directory?: Directory;
  initialScoutId?: string;
  initialState?: PathfindingState;
  paused?: boolean;
  owner?: boolean;
};

export default function PathfindingView({
  directory,
  initialScoutId,
  initialState,
  paused = false,
  owner = true,
}: PathfindingViewProps) {
  const t = useCopy(pathfindingCopy);

  const [state, setState] = useState<PathfindingState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [tab, setTab] = useState<Tab>("fork");
  const rightPaneRef = useRef<HTMLDivElement>(null);

  const [scoutDraft, setScoutDraft] = useState<string>(
    initialState?.scoutId ?? initialScoutId ?? "",
  );
  const [selectedBranchId, setSelectedBranchId] = useState<string>(
    initialState?.currentFork.branches[0]?.id ?? "standard-corridor",
  );
  const [captainNote, setCaptainNote] = useState<string>("");

  useEffect(() => {
    rightPaneRef.current?.scrollTo?.({ top: 0 });
  }, [tab]);

  const scouts = useMemo(() => {
    if (state?.hiredScouts) {
      return state.hiredScouts.map((o) => ({ id: o.id, name: o.name, role: o.role }));
    }
    const members = directory?.members ?? [];
    return members
      .filter((m) => m.kind === "agent")
      .map((m) => ({ id: m.id, name: m.name, role: m.role }));
  }, [state, directory]);

  const syncFromState = useCallback((next: PathfindingState, syncDrafts = true) => {
    setState((prev) => {
      if (syncDrafts) {
        setScoutDraft(next.scoutId ?? "");
      } else if (prev) {
        setScoutDraft((cur) => (cur === (prev.scoutId ?? "") ? (next.scoutId ?? "") : cur));
      }
      return next;
    });
    setSelectedBranchId((prev) => {
      const existing = next.currentFork.branches.find((b) => b.id === prev);
      if (existing && existing.available) return existing.id;
      return next.currentFork.branches.find((b) => b.available)?.id ?? "standard-corridor";
    });
  }, []);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setError(null);
      try {
        const next = await fetchPathfindingState(signal);
        syncFromState(next, true);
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
    if (initialState) return;
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [initialState, load]);

  const inTransit = state?.phase === "in-transit" && Boolean(state.activeLeg);

  useEffect(() => {
    if (initialState || paused || !inTransit) return;
    let activeController: AbortController | null = null;
    const timer = window.setInterval(() => {
      activeController?.abort();
      const controller = new AbortController();
      activeController = controller;
      void fetchPathfindingState(controller.signal)
        .then((next) => syncFromState(next, false))
        .catch(() => {
          // Silent background flight progress sync; explicit refresh/mutation surfaces errors.
        });
    }, 1000);
    return () => {
      window.clearInterval(timer);
      activeController?.abort();
    };
  }, [initialState, paused, inTransit, syncFromState]);

  const canWrite = owner && !paused;
  const activeScoutReady = state?.scoutStatus === "active";

  const scoutOptions = useMemo(() => {
    const base = [{ value: "", label: t.unassignedScout }];
    for (const sc of scouts) {
      base.push({ value: sc.id, label: `${sc.name} · ${sc.role}` });
    }
    if (scoutDraft && !scouts.some((sc) => sc.id === scoutDraft)) {
      base.push({ value: scoutDraft, label: t.departedScout(scoutDraft) });
    }
    return base;
  }, [scouts, scoutDraft, t]);

  const selectedBranch: RouteBranch | null = useMemo(() => {
    if (!state) return null;
    return (
      state.currentFork.branches.find((b) => b.id === selectedBranchId) ??
      state.currentFork.branches[0] ??
      null
    );
  }, [state, selectedBranchId]);

  const handleSaveScout = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await setRouteScout(scoutDraft || null, state.revision);
      syncFromState(next, true);
      setNotice(t.scoutSavedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRunScout = async () => {
    if (!state || !canWrite || inTransit) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await runRouteScout(state.revision);
      syncFromState(res.state, true);
      setNotice(t.scoutCompleteNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCommitDecision = async () => {
    if (!state || !canWrite || inTransit || !selectedBranch || !selectedBranch.available) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await decideCourseFork(
        state.currentFork.id,
        selectedBranch.id,
        captainNote.trim(),
        state.revision,
      );
      syncFromState(res.state, true);
      setCaptainNote("");
      setNotice(
        t.decisionCommittedNotice(
          t.branchTitle(res.decision.branchKind),
          t.sectorName(
            res.activeLeg.destinationSectorKey,
            res.activeLeg.forkIndex + 1,
            res.activeLeg.destinationSector,
          ),
        ),
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const openBranchCount =
    state?.currentFork.branches.filter((b) => b.available).length ?? 0;
  const totalBranchCount = state?.currentFork.branches.length ?? 3;
  const forkConfidence = state?.currentFork.branches[0]?.confidence ?? "incomplete";
  const activeLeg = state?.activeLeg ?? null;
  const currentSectorLabel = state
    ? t.sectorName(state.currentFork.sectorKey, state.currentFork.index, state.currentFork.sectorName)
    : "";
  const activeLegOriginLabel = activeLeg
    ? t.sectorName(activeLeg.originSectorKey, activeLeg.forkIndex, activeLeg.originSector)
    : "";
  const activeLegDestLabel = activeLeg
    ? t.sectorName(activeLeg.destinationSectorKey, activeLeg.forkIndex + 1, activeLeg.destinationSector)
    : "";
  const activeLegBranchLabel = activeLeg ? t.branchTitle(activeLeg.branchKind) : "";

  return (
    <div className={s.shell}>
      <header className={s.header}>
        <div className={s.headerText}>
          <h2>{t.title}</h2>
          <p>{t.subtitle}</p>
        </div>
        <div className={s.headerActions}>
          <Badge>
            <Activity size={12} aria-hidden />{" "}
            {t.phaseBadge(state?.phase ?? "at-fork", paused)}
          </Badge>
          <Badge>
            <Telescope size={12} aria-hidden />{" "}
            {state?.scoutPostBuilt ? t.modeScoutPost : t.modeSharedBridge}
          </Badge>
          {canWrite && (
            <Button
              variant="primary"
              onClick={() => void handleRunScout()}
              disabled={busy || !state || !activeScoutReady || inTransit}
            >
              <Telescope size={15} aria-hidden />
              {busy ? t.scoutingBusy : t.runScoutButton}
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
      {state?.postLostSinceScout && (
        <Notice error>
          <AlertTriangle size={15} aria-hidden /> {t.postLostBanner}
        </Notice>
      )}
      {scouts.length === 0 && <Notice>{t.noScoutsNotice}</Notice>}
      {state?.scoutStatus === "departed" && state.scoutId && (
        <Notice error>{t.departedScoutNotice(state.scoutId)}</Notice>
      )}
      {error && (
        <Notice error>
          <span>{error}</span>
          <Button variant="ghost" onClick={() => void load()}>
            {t.retry}
          </Button>
        </Notice>
      )}
      {notice && <Notice>{notice}</Notice>}

      {loading && !state ? (
        <div className={s.empty}>{t.loading}</div>
      ) : (
        <>
          {activeLeg && state && (
            <CutFrame as="section" className={s.transitCard} aria-label={t.transitCardTitle}>
              <div className={s.cardHead}>
                <h3 className={s.cardTitle}>
                  <Navigation size={15} aria-hidden /> {t.transitCardTitle} · {activeLegBranchLabel}
                </h3>
                <div className={s.badges}>
                  <Badge>{t.phaseBadge("in-transit", paused)}</Badge>
                  <Badge>{activeLeg.progressPct}%</Badge>
                </div>
              </div>
              <div className={s.metaRow}>
                <span>{t.transitRouteLabel(activeLegOriginLabel, activeLegDestLabel)}</span>
              </div>
              <div
                className={s.progressTrack}
                role="progressbar"
                aria-valuenow={activeLeg.progressPct}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div className={s.progressFill} style={{ width: `${activeLeg.progressPct}%` }} />
              </div>
              <div className={s.statsGrid}>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.transitRemainingLabel}</span>
                  <span className={s.statValue}>
                    {formatFlightClock(activeLeg.remainingFlightMs)}
                  </span>
                </div>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.transitDistanceLabel}</span>
                  <span className={s.statValue}>
                    {t.distanceKm(activeLeg.traveledDistanceKm)} /{" "}
                    {t.distanceKm(activeLeg.plannedDistanceKm)}
                  </span>
                </div>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.transitSpeedLabel}</span>
                  <span className={s.statValue}>
                    {t.speedKmPerSec(state.shipSpeedKmPerSec)}
                  </span>
                </div>
              </div>
              {paused && <p className={s.hint}>{t.transitPausedHint}</p>}
              {activeLeg.postLostInTransit && (
                <div className={s.uncertaintyBox}>{t.transitPostLostHint}</div>
              )}
              <p className={s.hint}>{t.transitLockedHint(activeLegDestLabel)}</p>
            </CutFrame>
          )}

          <div className={s.topGrid}>
            <CutFrame as="section" className={s.card}>
              <div className={s.cardHead}>
                <h3 className={s.cardTitle}>
                  <Telescope size={15} aria-hidden /> {t.scoutCardTitle}
                </h3>
                <Badge>
                  {state?.scoutPostBuilt ? t.modeScoutPost : t.modeSharedBridge}
                </Badge>
              </div>
              <p className={s.hint}>
                {state?.scoutPostBuilt ? t.postOnlineHint : t.postOfflineHint}
              </p>
              <label className={s.fieldBox}>
                <span>{t.scoutSelectLabel}</span>
                <Select
                  aria-label={t.scoutSelectLabel}
                  value={scoutDraft}
                  onChange={setScoutDraft}
                  options={scoutOptions}
                  disabled={!canWrite || busy}
                />
              </label>
              {canWrite && (
                <div className={s.actionsRow}>
                  <Button
                    variant="secondary"
                    onClick={() => void handleSaveScout()}
                    disabled={busy || scoutDraft === (state?.scoutId ?? "")}
                  >
                    {t.assignScoutButton}
                  </Button>
                </div>
              )}
            </CutFrame>

            <CutFrame as="section" className={s.card}>
              <div className={s.cardHead}>
                <h3 className={s.cardTitle}>
                  <Compass size={15} aria-hidden /> {t.forkCardTitle}
                </h3>
                {state && <Badge>{currentSectorLabel}</Badge>}
              </div>
              <div className={s.statsGrid}>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.statAvailable}</span>
                  <span className={s.statValue}>
                    {openBranchCount}/{totalBranchCount}
                  </span>
                </div>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.statDistance}</span>
                  <span className={s.statValue}>
                    {t.distanceKm(state?.totalDistanceKm ?? 0)}
                  </span>
                </div>
                <div className={s.statTile}>
                  <span className={s.statLabel}>{t.statConfidence}</span>
                  <span className={s.statValue}>{t.confidenceLabel(forkConfidence)}</span>
                </div>
              </div>
              {state?.currentFork.scoutReport && (
                <div className={s.reportBox}>
                  <div className={s.badges}>
                    <Badge>{t.reportBy(state.currentFork.scoutReport.scoutName)}</Badge>
                    {state.currentFork.scoutReport.inboxLetterId && (
                      <Badge>
                        {t.inboxDeliveredBadge(state.currentFork.scoutReport.inboxLetterId)}
                      </Badge>
                    )}
                    {state.currentFork.scoutReport.deduplicated && (
                      <Badge>{t.deduplicatedBadge}</Badge>
                    )}
                  </div>
                  <p className={s.hint}>
                    {t.scoutReportSummary(
                      state.currentFork.scoutReport.scoutName,
                      currentSectorLabel,
                      state.currentFork.scoutReport.withScoutPost,
                    )}
                  </p>
                </div>
              )}
            </CutFrame>
          </div>

          <div className={s.tabs} role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "fork"}
              data-active={tab === "fork"}
              className={s.tab}
              onClick={() => setTab("fork")}
            >
              {t.tabFork}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "history"}
              data-active={tab === "history"}
              className={s.tab}
              onClick={() => setTab("history")}
            >
              {t.tabHistory(state?.history.length ?? 0)}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "log"}
              data-active={tab === "log"}
              className={s.tab}
              onClick={() => setTab("log")}
            >
              {t.tabLog(state?.eventLog.length ?? 0)}
            </button>
          </div>

          <div className={s.workspace}>
            <div className={s.pane}>
              {tab === "fork" &&
                (state?.currentFork.branches ?? []).map((branch) => {
                  const isSelected = branch.id === selectedBranch?.id;
                  const branchName = t.branchTitle(branch.kind);
                  const destLabel = t.sectorName(
                    branch.destinationSectorKey,
                    (state?.currentFork.index ?? 1) + 1,
                    branch.destinationSector,
                  );
                  const hazardText = t.branchHazardSummary(
                    branch.kind,
                    branch.confidence,
                    branch.available,
                  );
                  const findingsText = t.branchFindingsSummary(
                    branch.kind,
                    branch.confidence,
                    branch.available,
                  );
                  const uncertaintyText = t.branchUncertaintyNote(
                    branch.kind,
                    branch.confidence,
                    branch.available,
                  );
                  return (
                    <CutFrame
                      key={branch.id}
                      as="article"
                      className={s.card}
                      data-selected={isSelected && !inTransit}
                      data-locked={!branch.available || inTransit}
                    >
                      <div className={s.cardHead}>
                        <h3 className={s.cardTitle}>{branchName}</h3>
                        <div className={s.badges}>
                          <Badge>{t.branchKindLabel(branch.kind)}</Badge>
                          {branch.isBaseRoute && <Badge>{t.baseRouteBadge}</Badge>}
                          {branch.requiresScoutPost && (
                            <Badge>
                              {branch.available ? t.extraBranchBadge : t.lockedPostBadge}
                            </Badge>
                          )}
                          <Badge>{t.confidenceLabel(branch.confidence)}</Badge>
                          {branch.eta.uncertain && <Badge>{t.uncertainBadge}</Badge>}
                        </div>
                      </div>

                      <ul className={s.metricList}>
                        <li className={s.metricItem}>
                          <span className={s.metricKey}>{t.metricDestination}</span>
                          <span className={s.metricVal}>{destLabel}</span>
                        </li>
                        <li className={s.metricItem}>
                          <span className={s.metricKey}>{t.metricEta}</span>
                          <span className={s.metricVal}>
                            {t.etaText(branch.eta)} · {t.distanceKm(branch.estimatedDistanceKm)}
                          </span>
                        </li>
                        <li className={s.metricItem}>
                          <span className={s.metricKey}>
                            {t.metricHazards} · {t.hazardLabel(branch.hazardLevel)}
                          </span>
                          <span className={s.metricVal}>{hazardText}</span>
                        </li>
                        <li className={s.metricItem}>
                          <span className={s.metricKey}>{t.metricFindings}</span>
                          <span className={s.metricVal}>{findingsText}</span>
                        </li>
                      </ul>

                      {uncertaintyText && (
                        <div className={s.uncertaintyBox}>{uncertaintyText}</div>
                      )}

                      <div className={s.actionsRow}>
                        <Button
                          variant={isSelected && !inTransit ? "primary" : "secondary"}
                          onClick={() => setSelectedBranchId(branch.id)}
                          disabled={busy || !branch.available || inTransit}
                        >
                          {isSelected && !inTransit ? t.selectedBranchBadge : t.selectBranchButton}
                        </Button>
                      </div>
                    </CutFrame>
                  );
                })}

              {tab === "history" &&
                (state && state.history.length > 0 ? (
                  state.history.map((entry) => {
                    const origLabel = t.sectorName(
                      entry.originSectorKey,
                      entry.forkIndex,
                      entry.sectorName,
                    );
                    const destLabel = entry.destinationSectorKey
                      ? t.sectorName(
                          entry.destinationSectorKey,
                          entry.forkIndex + 1,
                          entry.destinationSector,
                        )
                      : entry.destinationSector;
                    return (
                      <CutFrame key={entry.id} as="article" className={s.card}>
                        <div className={s.cardHead}>
                          <h3 className={s.cardTitle}>{t.branchTitle(entry.branchKind)}</h3>
                          <div className={s.badges}>
                            <Badge>
                              {entry.completed ? t.statusArrived : t.statusInTransit}
                            </Badge>
                            <Badge>{t.confidenceLabel(entry.intelConfidence)}</Badge>
                            {entry.wasBaseFallback && <Badge>{t.baseFallbackBadge}</Badge>}
                          </div>
                        </div>
                        <div className={s.metaRow}>
                          <span>
                            {destLabel ? t.transitRouteLabel(origLabel, destLabel) : origLabel}
                          </span>
                        </div>
                        <div className={s.metaRow}>
                          <span>{t.decidedBy(entry.decidedBy)}</span>
                          {entry.scoutedBy && <span>{t.scoutedBy(entry.scoutedBy)}</span>}
                          {entry.plannedDurationMs > 0 && (
                            <span>{t.durationMinutes(entry.plannedDurationMs)}</span>
                          )}
                          {entry.plannedDistanceKm > 0 && (
                            <span>{t.distanceKm(entry.plannedDistanceKm)}</span>
                          )}
                        </div>
                        <p className={s.bodyText}>
                          {t.branchHazardSummary(entry.branchKind, entry.intelConfidence, true)}
                        </p>
                        <p className={s.hint}>
                          {t.branchFindingsSummary(entry.branchKind, entry.intelConfidence, true)}
                        </p>
                        {entry.captainNote && (
                          <p className={s.bodyText}>«{entry.captainNote}»</p>
                        )}
                      </CutFrame>
                    );
                  })
                ) : (
                  <div className={s.empty}>{t.emptyHistory}</div>
                ))}

              {tab === "log" &&
                (state && state.eventLog.length > 0 ? (
                  state.eventLog.map((entry) => (
                    <div key={entry.id} className={s.logRow}>
                      <div className={s.badges}>
                        <Badge>{t.logKindLabel(entry.kind)}</Badge>
                      </div>
                      <span>{t.logSummary(entry)}</span>
                    </div>
                  ))
                ) : (
                  <div className={s.empty}>{t.emptyLog}</div>
                ))}
            </div>

            <div className={s.pane} ref={rightPaneRef}>
              {selectedBranch && state && (() => {
                const selectedBranchName = t.branchTitle(selectedBranch.kind);
                const selectedDestLabel = t.sectorName(
                  selectedBranch.destinationSectorKey,
                  state.currentFork.index + 1,
                  selectedBranch.destinationSector,
                );
                const selectedUncertainty = t.branchUncertaintyNote(
                  selectedBranch.kind,
                  selectedBranch.confidence,
                  selectedBranch.available,
                );
                return (
                  <CutFrame as="section" className={s.card} aria-label={t.captainDecisionTitle}>
                    <div className={s.cardHead}>
                      <h3 className={s.cardTitle}>
                        <Navigation size={15} aria-hidden /> {t.captainDecisionTitle}
                      </h3>
                      <Badge>{t.forkBadge(state.currentFork.index)}</Badge>
                    </div>
                    <div className={s.metaRow}>
                      <span>{selectedBranchName}</span>
                      <span>{t.etaText(selectedBranch.eta)}</span>
                    </div>
                    <div className={s.metaRow}>
                      <span>{t.transitRouteLabel(currentSectorLabel, selectedDestLabel)}</span>
                    </div>
                    <p className={s.bodyText}>
                      {t.branchHazardSummary(
                        selectedBranch.kind,
                        selectedBranch.confidence,
                        selectedBranch.available,
                      )}
                    </p>
                    <p className={s.hint}>
                      {t.branchFindingsSummary(
                        selectedBranch.kind,
                        selectedBranch.confidence,
                        selectedBranch.available,
                      )}
                    </p>
                    {selectedUncertainty && (
                      <div className={s.uncertaintyBox}>{selectedUncertainty}</div>
                    )}

                    {inTransit && activeLeg && (
                      <p className={s.hint}>{t.transitLockedHint(activeLegDestLabel)}</p>
                    )}
                    {!inTransit && !selectedBranch.available && (
                      <p className={s.hint}>{t.lockedBranchHint}</p>
                    )}

                    <Field
                      label={t.captainNoteLabel}
                      type="text"
                      value={captainNote}
                      onChange={(e) => setCaptainNote(e.target.value)}
                      placeholder={t.captainNotePlaceholder}
                      disabled={!canWrite || busy || inTransit || !selectedBranch.available}
                    />

                    {!owner && <p className={s.hint}>{t.captainOnlyDecisionHint}</p>}

                    {canWrite && (
                      <div className={s.actionsRow}>
                        <Button
                          variant="primary"
                          onClick={() => void handleCommitDecision()}
                          disabled={busy || inTransit || !selectedBranch.available}
                        >
                          <Navigation size={14} aria-hidden />
                          {t.commitDecisionButton(selectedBranchName)}
                        </Button>
                      </div>
                    )}
                  </CutFrame>
                );
              })()}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
