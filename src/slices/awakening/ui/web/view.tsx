import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, BookOpen, RefreshCw, Sparkles, Trash2, UserPlus } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import {
  addHandbookEntry,
  confirmAwakening,
  extractErrorCode,
  fetchAwakeningState,
  removeHandbookEntry,
  type AwakeningState,
} from "./client";
import {
  awakeningCopy,
  dossierText,
  errorMessage,
  fillTemplate,
  formatNumber,
  roleName,
  traitName,
} from "./labels";
import styles from "./awakening.module.css";

export type AwakeningProps = Partial<Feature> & {
  paused?: boolean;
  owner?: boolean;
  hosted?: boolean;
  initialState?: AwakeningState;
};

type AwakeningTab = "candidates" | "handbook" | "onboarded";

export default function AwakeningView({
  paused = false,
  owner = true,
  initialState,
}: AwakeningProps) {
  const { language } = useLocale();
  const copy = useCopy(awakeningCopy);

  const [state, setState] = useState<AwakeningState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [loadError, setLoadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [feedback, setFeedback] = useState("");
  const [tab, setTab] = useState<AwakeningTab>("candidates");
  const [selectedId, setSelectedId] = useState<string | null>(
    initialState?.emergency.proposedCandidateId ?? initialState?.candidates[0]?.id ?? null,
  );
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [confirmBusy, setConfirmBusy] = useState(false);

  const [hbTitle, setHbTitle] = useState("");
  const [hbBody, setHbBody] = useState("");
  const [hbBusy, setHbBusy] = useState(false);
  const wakeSeq = useRef(0);

  const effectivePaused = paused || Boolean(state?.paused);

  const loadState = useCallback(
    async (silent = false, signal?: AbortSignal) => {
      if (!silent) setLoading(true);
      try {
        const next = await fetchAwakeningState(signal);
        if (signal?.aborted) return;
        setState(next);
        setSelectedId((prev) => {
          if (prev && next.candidates.some((c) => c.id === prev)) return prev;
          return next.emergency.proposedCandidateId ?? next.candidates[0]?.id ?? null;
        });
        setLoadError("");
      } catch {
        if (signal?.aborted) return;
        if (!silent) setLoadError(copy.loadFailed);
      } finally {
        if (!signal?.aborted && !silent) setLoading(false);
      }
    },
    [copy.loadFailed],
  );

  useEffect(() => {
    if (initialState) return;
    const controller = new AbortController();
    void loadState(false, controller.signal);
    return () => controller.abort();
  }, [initialState, loadState]);

  const selectedCandidate = useMemo(() => {
    if (!state) return null;
    return state.candidates.find((c) => c.id === selectedId) ?? state.candidates[0] ?? null;
  }, [state, selectedId]);

  const proposedCandidate = useMemo(() => {
    if (!state?.emergency.proposedCandidateId) return null;
    return state.candidates.find((c) => c.id === state.emergency.proposedCandidateId) ?? null;
  }, [state]);

  async function handleConfirm() {
    if (!state || !selectedCandidate || !owner || effectivePaused || confirmBusy) return;
    setConfirmBusy(true);
    setActionError("");
    setFeedback("");
    wakeSeq.current += 1;
    const requestId = `f41-wake-${state.revision}-${selectedCandidate.id}-${wakeSeq.current}`;
    try {
      const next = await confirmAwakening({
        colonistId: selectedCandidate.id,
        confirmPodCode: selectedCandidate.podCode,
        confirmed: true,
        expectedRevision: state.revision,
        expectedArkRevision: state.arkRevision,
        requestId,
      });
      setState(next);
      setConfirmOpen(false);
      setSelectedId(next.candidates[0]?.id ?? null);
      setFeedback(
        fillTemplate(copy.awakenedFeedback, {
          name: selectedCandidate.name,
          pod: selectedCandidate.podCode,
          edition: next.handbook.edition,
        }),
      );
    } catch (error) {
      const code = extractErrorCode(error);
      setActionError(errorMessage(copy, code));
      setConfirmOpen(false);
      if (code === "revision_conflict" || code === "already_awake" || code === "no_free_berth") {
        void loadState(true);
      }
    } finally {
      setConfirmBusy(false);
    }
  }

  async function handleAddHandbook() {
    if (!state || !owner || effectivePaused || hbBusy) return;
    if (!hbTitle.trim() || !hbBody.trim()) {
      setActionError(errorMessage(copy, "invalid_handbook_entry"));
      return;
    }
    setHbBusy(true);
    setActionError("");
    setFeedback("");
    try {
      const next = await addHandbookEntry({
        title: hbTitle.trim(),
        body: hbBody.trim(),
        expectedRevision: state.revision,
      });
      setState(next);
      setHbTitle("");
      setHbBody("");
      setFeedback(fillTemplate(copy.handbookSavedFeedback, { edition: next.handbook.edition }));
    } catch (error) {
      setActionError(errorMessage(copy, extractErrorCode(error)));
    } finally {
      setHbBusy(false);
    }
  }

  async function handleRemoveHandbook(entryId: string) {
    if (!state || !owner || effectivePaused || hbBusy) return;
    setHbBusy(true);
    setActionError("");
    setFeedback("");
    try {
      const next = await removeHandbookEntry(entryId);
      setState(next);
      setFeedback(fillTemplate(copy.handbookSavedFeedback, { edition: next.handbook.edition }));
    } catch (error) {
      setActionError(errorMessage(copy, extractErrorCode(error)));
    } finally {
      setHbBusy(false);
    }
  }

  if (loading && !state) {
    return (
      <section className={styles.shell} aria-label={copy.title}>
        <Notice>{copy.loading}</Notice>
      </section>
    );
  }

  if (!state) {
    return (
      <section className={styles.shell} aria-label={copy.title}>
        <Notice error>{loadError || copy.loadFailed}</Notice>
        <div className={styles.actionsRow}>
          <Button variant="primary" onClick={() => void loadState(false)}>
            {copy.retry}
          </Button>
        </div>
      </section>
    );
  }

  const berthsFull = state.berths.available === 0;
  const isEmergencyProposal = state.emergency.status === "tasks-suspended-propose-awakening";
  const isCrewExhausted = state.emergency.status === "crew-exhausted";

  return (
    <section className={styles.shell} aria-label={copy.title} data-testid="awakening-panel">
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h2>{copy.title}</h2>
          <p>{copy.subtitle}</p>
        </div>
        <div className={styles.headerActions}>
          {isCrewExhausted && (
            <span className={`${styles.badge} ${styles.badgeDanger}`} data-testid="awakening-exhausted-badge">
              {copy.exhaustedBadge}
            </span>
          )}
          <span className={styles.badge}>
            <BookOpen size={13} aria-hidden="true" />
            {fillTemplate(copy.handbookEditionBadge, { edition: state.handbook.edition })}
          </span>
          <Button onClick={() => void loadState(false)} disabled={loading}>
            <RefreshCw size={14} aria-hidden="true" />
            {copy.refresh}
          </Button>
        </div>
      </header>

      {effectivePaused && <Notice>{copy.pausedNotice}</Notice>}
      {!owner && <Notice>{copy.readOnlyNotice}</Notice>}
      {loadError && <Notice error>{loadError}</Notice>}
      {actionError && <Notice error>{actionError}</Notice>}
      {feedback && <Notice>{feedback}</Notice>}

      {isEmergencyProposal && proposedCandidate && (
        <div className={styles.emergencyCard} role="alert" data-testid="awakening-emergency-banner">
          <h3 className={styles.alertTitle}>
            <AlertTriangle size={16} aria-hidden="true" />
            {copy.emergencyProposalTitle}
          </h3>
          <p className={styles.hintText}>
            {fillTemplate(copy.emergencyProposalBody, {
              name: proposedCandidate.name,
              pod: proposedCandidate.podCode,
            })}
          </p>
          {(state.emergency.suspendedTaskCount ?? 0) > 0 && (
            <p className={styles.hintText} data-testid="awakening-suspended-tasks-note">
              {fillTemplate(copy.emergencySuspendedTasksNote, {
                count: state.emergency.suspendedTaskCount ?? 0,
              })}
            </p>
          )}
          <div className={styles.actionsRow}>
            <Button
              variant="primary"
              onClick={() => {
                setTab("candidates");
                setSelectedId(proposedCandidate.id);
                setConfirmOpen(true);
              }}
            >
              {copy.emergencyProposeAction}
            </Button>
          </div>
        </div>
      )}

      {isCrewExhausted && state.emergency.exhaustionOutcome && (
        <div className={styles.exhaustedCard} role="alert" data-testid="awakening-exhaustion-outcome">
          <h3 className={styles.alertTitle}>
            <AlertTriangle size={16} aria-hidden="true" />
            {copy.exhaustedTitle}
          </h3>
          <p className={styles.hintText}>
            {fillTemplate(copy.exhaustedBody, {
              km: formatNumber(state.emergency.exhaustionOutcome.atKm, language),
            })}
          </p>
        </div>
      )}

      <div className={styles.statsRow}>
        <div className={styles.statCard}>
          <span className={styles.statLabel}>{copy.statSleeping}</span>
          <span className={styles.statValue} data-testid="awakening-sleeping-count">
            {state.counts.sleeping}
          </span>
        </div>
        <div className={styles.statCard}>
          <span className={styles.statLabel}>{copy.statActive}</span>
          <span className={styles.statValue} data-testid="awakening-active-count">
            {state.counts.awake}
          </span>
        </div>
        <div className={styles.statCard}>
          <span className={styles.statLabel}>{copy.statBerths}</span>
          <span className={styles.statValue} data-testid="awakening-free-berths">
            {state.berths.available}
          </span>
          <span className={styles.statSub}>
            {fillTemplate(copy.berthDetail, {
              occupied: state.berths.occupied,
              capacity: state.berths.capacity,
            })}
          </span>
        </div>
        <div className={styles.statCard}>
          <span className={styles.statLabel}>{copy.statHandbook}</span>
          <span className={styles.statValue}>v{state.handbook.edition}</span>
        </div>
      </div>

      {berthsFull && state.counts.sleeping > 0 && (
        <Notice>
          {fillTemplate(copy.berthsFullBanner, {
            occupied: state.berths.occupied,
            capacity: state.berths.capacity,
          })}
        </Notice>
      )}

      <div className={styles.tabs} role="tablist" aria-label={copy.title}>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "candidates"}
          data-active={tab === "candidates"}
          className={styles.tab}
          onClick={() => setTab("candidates")}
        >
          {copy.tabCandidates} ({state.candidates.length})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "handbook"}
          data-active={tab === "handbook"}
          className={styles.tab}
          onClick={() => setTab("handbook")}
        >
          {copy.tabHandbook} ({state.handbook.entries.length})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "onboarded"}
          data-active={tab === "onboarded"}
          className={styles.tab}
          onClick={() => setTab("onboarded")}
        >
          {copy.tabOnboarded} ({state.onboardings.length})
        </button>
      </div>

      {tab === "candidates" && (
        <div className={styles.workspace}>
          <div className={styles.card}>
            {state.candidates.length === 0 ? (
              <p className={styles.hintText}>{copy.noCandidates}</p>
            ) : (
              <div className={styles.candidateList}>
                {state.candidates.map((cand) => {
                  const isSelected = selectedCandidate?.id === cand.id;
                  const isProposed = state.emergency.proposedCandidateId === cand.id;
                  return (
                    <button
                      type="button"
                      key={cand.id}
                      className={styles.candidateItem}
                      data-selected={isSelected}
                      data-proposed={isProposed}
                      data-candidate-id={cand.id}
                      onClick={() => {
                        setSelectedId(cand.id);
                        setConfirmOpen(false);
                        setActionError("");
                      }}
                    >
                      <div className={styles.candidateInfo}>
                        <span className={styles.candidateName}>{cand.name}</span>
                        <span className={styles.candidateMeta}>
                          {copy.podLabel} {cand.podCode} · {roleName(copy, cand.roleKey)}
                        </span>
                      </div>
                      <span className={`${styles.badge} ${isProposed ? styles.badgeWarn : ""}`}>
                        {copy.startLevelBadge}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <div className={styles.card} data-testid="awakening-dossier">
            {!selectedCandidate ? (
              <p className={styles.hintText}>{copy.selectCandidateHint}</p>
            ) : (
              <>
                <h3 className={styles.cardTitle}>
                  <UserPlus size={16} aria-hidden="true" />
                  {selectedCandidate.name} · {selectedCandidate.podCode}
                </h3>
                <p className={styles.hintText}>{roleName(copy, selectedCandidate.roleKey)}</p>

                <div className={styles.dossierBox}>
                  <span className={styles.statLabel}>{copy.dossierLabel}</span>
                  <p>{dossierText(copy, selectedCandidate.dossierKey)}</p>
                </div>

                <div className={styles.dossierBox}>
                  <span className={styles.statLabel}>{copy.traitsLabel}</span>
                  <div className={styles.badges}>
                    {selectedCandidate.traitKeys.map((t) => (
                      <span key={t} className={styles.badge}>
                        {traitName(copy, t)}
                      </span>
                    ))}
                  </div>
                </div>

                <div className={styles.dossierBox}>
                  <span className={styles.statLabel}>{copy.startingProfileTitle}</span>
                  <div className={styles.badges}>
                    <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                      <Sparkles size={12} aria-hidden="true" />
                      {copy.startLevelBadge}
                    </span>
                    <span className={styles.badge}>{copy.freshMemoryBadge}</span>
                    <span className={styles.badge}>{copy.freshRelationsBadge}</span>
                    <span className={styles.badge}>
                      {fillTemplate(copy.handbookAttachedBadge, { edition: state.handbook.edition })}
                    </span>
                  </div>
                </div>

                {!confirmOpen ? (
                  <div className={styles.actionsRow}>
                    <Button
                      variant="primary"
                      onClick={() => {
                        setActionError("");
                        setConfirmOpen(true);
                      }}
                      disabled={
                        !owner ||
                        effectivePaused ||
                        berthsFull ||
                        state.phase === "landed" ||
                        confirmBusy
                      }
                    >
                      {copy.awakenButton}
                    </Button>
                  </div>
                ) : (
                  <div className={styles.confirmBox} data-testid="awakening-confirm-box">
                    <h4 className={styles.cardTitle}>
                      {fillTemplate(copy.confirmTitle, {
                        name: selectedCandidate.name,
                        pod: selectedCandidate.podCode,
                      })}
                    </h4>
                    <p className={styles.hintText}>
                      {fillTemplate(copy.confirmBody, {
                        name: selectedCandidate.name,
                        role: roleName(copy, selectedCandidate.roleKey),
                        edition: state.handbook.edition,
                        nextOccupied: state.berths.occupied + 1,
                        capacity: state.berths.capacity,
                      })}
                    </p>
                    <div className={styles.actionsRow}>
                      <Button
                        variant="primary"
                        onClick={() => void handleConfirm()}
                        disabled={!owner || effectivePaused || confirmBusy}
                      >
                        {confirmBusy ? copy.confirmBusy : copy.confirmButton}
                      </Button>
                      <Button onClick={() => setConfirmOpen(false)} disabled={confirmBusy}>
                        {copy.cancelButton}
                      </Button>
                    </div>
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      )}

      {tab === "handbook" && (
        <div className={styles.card}>
          <p className={styles.hintText}>{copy.handbookIntro}</p>
          <div className={styles.entryList}>
            {state.handbook.entries.map((entry) => {
              const builtinCopy = entry.topicKey ? copy.builtinHandbook[entry.topicKey] : undefined;
              const title = builtinCopy ? builtinCopy.title : (entry.title ?? entry.id);
              const body = builtinCopy ? builtinCopy.body : (entry.body ?? "");
              return (
                <article key={entry.id} className={styles.entryCard} data-handbook-id={entry.id}>
                  <div className={styles.entryHead}>
                    <span className={styles.entryTitle}>{title}</span>
                    <div className={styles.badges}>
                      <span className={styles.badge}>
                        {entry.builtin
                          ? copy.handbookCoreBadge
                          : fillTemplate(copy.handbookCustomBadge, { author: entry.addedBy })}
                      </span>
                      {!entry.builtin && owner && (
                        <Button
                          onClick={() => void handleRemoveHandbook(entry.id)}
                          disabled={effectivePaused || hbBusy}
                        >
                          <Trash2 size={13} aria-hidden="true" />
                          {copy.handbookRemoveButton}
                        </Button>
                      )}
                    </div>
                  </div>
                  <p className={styles.entryBody}>{body}</p>
                </article>
              );
            })}
          </div>

          {owner && (
            <div className={styles.formGrid}>
              <h3 className={styles.cardTitle}>{copy.handbookFormTitle}</h3>
              <div className={styles.field}>
                <label htmlFor="hb-title">{copy.handbookTitleLabel}</label>
                <input
                  id="hb-title"
                  className={styles.input}
                  maxLength={80}
                  value={hbTitle}
                  placeholder={copy.handbookTitlePlaceholder}
                  onChange={(e) => setHbTitle(e.currentTarget.value)}
                  disabled={effectivePaused || hbBusy}
                />
              </div>
              <div className={styles.field}>
                <label htmlFor="hb-body">{copy.handbookBodyLabel}</label>
                <textarea
                  id="hb-body"
                  className={styles.textarea}
                  maxLength={320}
                  value={hbBody}
                  placeholder={copy.handbookBodyPlaceholder}
                  onChange={(e) => setHbBody(e.currentTarget.value)}
                  disabled={effectivePaused || hbBusy}
                />
              </div>
              <div className={styles.actionsRow}>
                <Button
                  variant="primary"
                  onClick={() => void handleAddHandbook()}
                  disabled={effectivePaused || hbBusy}
                >
                  {hbBusy ? copy.handbookAddBusy : copy.handbookAddButton}
                </Button>
              </div>
            </div>
          )}
        </div>
      )}

      {tab === "onboarded" && (
        <div className={styles.card}>
          {state.onboardings.length === 0 ? (
            <p className={styles.hintText}>{copy.onboardedEmpty}</p>
          ) : (
            <div className={styles.entryList}>
              {[...state.onboardings].reverse().map((item) => (
                <article key={`${item.colonistId}-${item.awakenedAtMs}`} className={styles.entryCard}>
                  <div className={styles.entryHead}>
                    <span className={styles.entryTitle}>
                      {item.name} · {roleName(copy, item.roleKey)}
                    </span>
                    <div className={styles.badges}>
                      <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                        {copy.startLevelBadge}
                      </span>
                      {item.resolvedEmergency && (
                        <span className={`${styles.badge} ${styles.badgeWarn}`}>
                          {copy.resolvedEmergencyBadge}
                        </span>
                      )}
                    </div>
                  </div>
                  <p className={styles.entryBody}>
                    {fillTemplate(copy.onboardedMeta, {
                      pod: item.podCode,
                      level: item.level,
                      edition: item.handbookEdition,
                      km: formatNumber(item.awakenedAtKm, language),
                      actor: item.awakenedBy,
                    })}
                  </p>
                </article>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
