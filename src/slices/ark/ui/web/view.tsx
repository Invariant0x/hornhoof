import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Compass, Flag, RefreshCw, Shield, Snowflake, UserCheck, Users } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import {
  awakenColonist,
  extractErrorCode,
  fetchArkState,
  landArk,
  type ArkState,
  type CryoColonist,
} from "./client";
import {
  arkCopy,
  errorMessage,
  fillTemplate,
  formatDuration,
  formatJourneyEntry,
  formatNumber,
  personKindLabel,
  roleName,
  waypointName,
} from "./labels";
import styles from "./ark.module.css";

export type ArkProps = Partial<Feature> & {
  paused?: boolean;
  owner?: boolean;
  hosted?: boolean;
  initialState?: ArkState;
};

type ArkTab = "archive" | "landing" | "history";
type ColonistFilter = "all" | "sleeping" | "awake";

export default function ArkView({
  paused = false,
  owner = true,
  initialState,
}: ArkProps) {
  const { language } = useLocale();
  const copy = useCopy(arkCopy);

  const [state, setState] = useState<ArkState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [loadError, setLoadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [feedback, setFeedback] = useState("");
  const [tab, setTab] = useState<ArkTab>("archive");
  const [filter, setFilter] = useState<ColonistFilter>("all");
  const [confirmTarget, setConfirmTarget] = useState<CryoColonist | null>(null);
  const [wakingId, setWakingId] = useState<string | null>(null);
  const [landingBusy, setLandingBusy] = useState(false);
  const [landingNote, setLandingNote] = useState("");
  const wakeSeq = useRef(0);

  const effectivePaused = paused || Boolean(state?.paused);

  const loadState = useCallback(
    async (silent = false, signal?: AbortSignal) => {
      if (!silent) setLoading(true);
      try {
        const next = await fetchArkState(signal);
        if (signal?.aborted) return;
        setState(next);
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

  useEffect(() => {
    if (initialState || !state || state.phase !== "in-transit" || effectivePaused) return;
    const timer = window.setInterval(() => {
      if (!document.hidden) void loadState(true);
    }, 2000);
    return () => window.clearInterval(timer);
  }, [initialState, state, effectivePaused, loadState]);

  const filteredColonists = useMemo(() => {
    if (!state) return [];
    if (filter === "all") return state.colonists;
    return state.colonists.filter((c) => c.status === filter);
  }, [state, filter]);

  const sleepingCount = useMemo(
    () => state?.colonists.filter((c) => c.status === "sleeping").length ?? 0,
    [state],
  );
  const awakenedPodCount = useMemo(
    () => state?.colonists.filter((c) => c.status === "awake").length ?? 0,
    [state],
  );

  const historyReversed = useMemo(() => {
    if (!state) return [];
    return [...state.journeyLog].reverse();
  }, [state]);

  async function handleConfirmAwaken() {
    if (!state || !confirmTarget || !owner || effectivePaused || wakingId) return;
    const target = confirmTarget;
    setWakingId(target.id);
    setActionError("");
    setFeedback("");
    wakeSeq.current += 1;
    const requestId = `ark-wake-${state.revision}-${target.id}-${wakeSeq.current}`;
    try {
      const next = await awakenColonist({
        colonistId: target.id,
        expectedRevision: state.revision,
        confirmed: true,
        confirmPodCode: target.podCode,
        requestId,
      });
      setState(next);
      setConfirmTarget(null);
      setFeedback(
        fillTemplate(copy.awakenedFeedback, {
          name: target.name,
          pod: target.podCode,
          total: next.counts.totalLiving,
        }),
      );
    } catch (error) {
      const code = extractErrorCode(error);
      setActionError(errorMessage(copy, code));
      setConfirmTarget(null);
      if (
        code === "revision_conflict" ||
        code === "already_awake" ||
        code === "already_landed" ||
        code === "no_free_berth"
      ) {
        void loadState(true);
      }
    } finally {
      setWakingId(null);
    }
  }

  async function handleLand() {
    if (!state || !owner || effectivePaused || landingBusy) return;
    setLandingBusy(true);
    setActionError("");
    setFeedback("");
    try {
      const next = await landArk(state.revision, landingNote);
      setState(next);
      setLandingNote("");
      setTab("landing");
    } catch (error) {
      const code = extractErrorCode(error);
      setActionError(errorMessage(copy, code));
      if (code === "revision_conflict" || code === "already_landed") {
        void loadState(true);
      }
    } finally {
      setLandingBusy(false);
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

  const phaseLabel =
    state.phase === "landed"
      ? copy.phaseLanded
      : state.phase === "approach-ready"
        ? copy.phaseApproachReady
        : copy.phaseInTransit;

  const phaseBadgeClass =
    state.phase === "landed"
      ? styles.badgeSuccess
      : state.phase === "approach-ready"
        ? styles.badgeReady
        : styles.badge;

  const destinationTitle = waypointName(copy, state.voyage.destinationKey);
  const nearestTitle = waypointName(copy, state.voyage.nearestTarget.key);
  const berthsFull = state.berths.available === 0;
  const deliveredCryoPods = state.colonists.filter((c) => c.status === "sleeping");

  return (
    <section className={styles.shell} aria-label={copy.title} data-testid="ark-panel">
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h2>{copy.title}</h2>
          <p>{copy.subtitle}</p>
        </div>
        <div className={styles.headerActions}>
          <span className={`${styles.badge} ${phaseBadgeClass}`} data-testid="ark-phase">
            {phaseLabel}
          </span>
          <span className={`${styles.badge} ${styles.badgeProtected}`}>
            <Shield size={13} aria-hidden="true" />
            {copy.coreBadge}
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

      <div className={styles.topGrid}>
        <article
          className={`${styles.card} ${state.phase === "landed" ? styles.cardLanded : styles.cardAccent}`}
        >
          <div className={styles.cardHead}>
            <h3 className={styles.cardTitle}>
              <Compass size={16} aria-hidden="true" />
              {copy.voyageTitle}
            </h3>
            <span className={styles.badge}>{copy.destinationBadge}</span>
          </div>

          <div className={styles.progressHeader}>
            <span>
              {copy.finalSiteLabel}: <strong>{destinationTitle}</strong>
            </span>
            <span data-testid="ark-distance">
              {formatNumber(state.voyage.distanceCoveredKm, language)} /{" "}
              {formatNumber(state.voyage.targetDistanceKm, language)} {copy.kmUnit} (
              {state.voyage.progressPct}%)
            </span>
          </div>

          <div
            className={styles.progressTrack}
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={state.voyage.progressPct}
            aria-label={copy.voyageTitle}
          >
            <div className={styles.progressFill} style={{ width: `${state.voyage.progressPct}%` }} />
          </div>

          <div className={styles.statsGrid}>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.remainingLabel}</span>
              <span className={styles.statValue}>
                {formatNumber(state.voyage.remainingDistanceKm, language)} {copy.kmUnit}
              </span>
            </div>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.nearestLabel}</span>
              <span className={styles.statValue}>{nearestTitle}</span>
            </div>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.flightTimeLabel}</span>
              <span className={styles.statValue} data-testid="ark-flight-time">
                {formatDuration(state.voyage.activeFlightMs)}
              </span>
            </div>
          </div>

          <div className={styles.waypointsRow}>
            {state.voyage.waypoints.map((wp) => (
              <div
                key={wp.key}
                className={styles.waypointPill}
                data-reached={wp.reached}
                data-final={wp.isFinal}
              >
                <span className={styles.waypointName}>{waypointName(copy, wp.key)}</span>
                <span className={styles.waypointMeta}>
                  {formatNumber(wp.distanceKm, language)} {copy.kmUnit} ·{" "}
                  {wp.reached ? copy.reachedBadge : wp.isFinal ? copy.destinationMarker : copy.upcomingBadge}
                </span>
              </div>
            ))}
          </div>
        </article>

        <article className={styles.card}>
          <div className={styles.cardHead}>
            <h3 className={styles.cardTitle}>
              <Snowflake size={16} aria-hidden="true" />
              {copy.coreCardTitle}
            </h3>
            <span className={`${styles.badge} ${styles.badgeProtected}`}>{copy.coreImmutable}</span>
          </div>

          <p className={styles.hintText}>
            <strong>{copy.coreModuleLabel}</strong> ·{" "}
            {state.core.cryoGalleryBuilt ? copy.coreCryoBuilt : copy.coreCryoNotBuilt}
          </p>

          <div className={styles.statsGrid}>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.countSleeping}</span>
              <span className={styles.statValue} data-testid="ark-sleeping-count">
                {state.counts.sleeping}
              </span>
            </div>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.countAwake}</span>
              <span className={styles.statValue} data-testid="ark-awake-count">
                {state.counts.awake}
              </span>
            </div>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.countTotalLiving}</span>
              <span className={styles.statValue} data-testid="ark-total-count">
                {state.counts.totalLiving}
              </span>
            </div>
          </div>

          <div className={styles.berthBar} data-full={berthsFull} data-testid="ark-berths">
            <span>
              {fillTemplate(copy.berthsSummary, {
                occupied: state.berths.occupied,
                capacity: state.berths.capacity,
                available: state.berths.available,
              })}
            </span>
          </div>

          <p className={styles.hintText}>
            {berthsFull ? copy.berthsFullHint : copy.coreProtectionNote}
          </p>
        </article>
      </div>

      <div className={styles.tabs} role="tablist" aria-label={copy.title}>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "archive"}
          data-active={tab === "archive"}
          className={styles.tab}
          onClick={() => setTab("archive")}
        >
          {copy.tabArchive} ({state.counts.totalLiving})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "landing"}
          data-active={tab === "landing"}
          className={styles.tab}
          onClick={() => setTab("landing")}
        >
          {copy.tabLanding}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "history"}
          data-active={tab === "history"}
          className={styles.tab}
          onClick={() => setTab("history")}
        >
          {copy.tabHistory} ({state.journeyLog.length})
        </button>
      </div>

      {tab === "archive" && (
        <div className={styles.card}>
          <h3 className={styles.sectionHeading}>
            <Users size={15} aria-hidden="true" /> {copy.activeSectionTitle} ({state.activeCrew.length})
          </h3>
          {state.activeCrew.length === 0 ? (
            <p className={styles.hintText}>{copy.noActiveCrew}</p>
          ) : (
            <div className={styles.colonistGrid} data-testid="ark-active-crew">
              {state.activeCrew.map((person) => (
                <div key={person.id} className={styles.colonistCard} data-status="awake">
                  <div className={styles.colonistInfo}>
                    <span className={styles.colonistName}>{person.name}</span>
                    <span className={styles.colonistMeta}>
                      {person.podCode ? `${copy.podLabel} ${person.podCode} · ` : ""}
                      {person.roleKey
                        ? roleName(copy, person.roleKey)
                        : person.roleLabel || personKindLabel(copy, person.kind)}
                    </span>
                  </div>
                  <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                    <UserCheck size={13} aria-hidden="true" />
                    {personKindLabel(copy, person.kind)}
                  </span>
                </div>
              ))}
            </div>
          )}

          <div className={styles.toolbar}>
            <h3 className={styles.sectionHeading}>
              {copy.archiveSectionTitle} ({state.colonists.length})
            </h3>
            <div className={styles.filterRow}>
              <button
                type="button"
                className={styles.filterChip}
                data-active={filter === "all"}
                onClick={() => setFilter("all")}
              >
                {copy.filterAll} ({state.colonists.length})
              </button>
              <button
                type="button"
                className={styles.filterChip}
                data-active={filter === "sleeping"}
                onClick={() => setFilter("sleeping")}
              >
                {copy.filterSleeping} ({sleepingCount})
              </button>
              <button
                type="button"
                className={styles.filterChip}
                data-active={filter === "awake"}
                onClick={() => setFilter("awake")}
              >
                {copy.filterAwake} ({awakenedPodCount})
              </button>
            </div>
          </div>

          <p className={styles.hintText}>{copy.invariantHint}</p>

          {confirmTarget && (
            <div className={styles.confirmBox} role="region" aria-label={copy.confirmAction} data-testid="ark-confirm-box">
              <h4 className={styles.confirmTitle}>
                {fillTemplate(copy.confirmTitle, {
                  name: confirmTarget.name,
                  pod: confirmTarget.podCode,
                })}
              </h4>
              <p className={styles.hintText}>
                {fillTemplate(copy.confirmBody, {
                  name: confirmTarget.name,
                  role: roleName(copy, confirmTarget.roleKey),
                  pod: confirmTarget.podCode,
                  nextOccupied: state.berths.occupied + 1,
                  capacity: state.berths.capacity,
                  total: state.counts.totalLiving,
                })}
              </p>
              <div className={styles.actionsRow}>
                <Button
                  variant="primary"
                  onClick={() => void handleConfirmAwaken()}
                  disabled={!owner || effectivePaused || wakingId !== null}
                >
                  {wakingId ? copy.awakeningBusy : copy.confirmAction}
                </Button>
                <Button onClick={() => setConfirmTarget(null)} disabled={wakingId !== null}>
                  {copy.cancelAction}
                </Button>
              </div>
            </div>
          )}

          <div className={styles.colonistGrid}>
            {filteredColonists.map((person) => {
              const isAwake = person.status === "awake";
              return (
                <div
                  key={person.id}
                  className={styles.colonistCard}
                  data-status={person.status}
                  data-colonist-id={person.id}
                >
                  <div className={styles.colonistInfo}>
                    <span className={styles.colonistName}>{person.name}</span>
                    <span className={styles.colonistMeta}>
                      {copy.podLabel} {person.podCode} · {roleName(copy, person.roleKey)}
                    </span>
                    <span className={styles.colonistMeta}>
                      {isAwake
                        ? typeof person.wokeAtKm === "number"
                          ? fillTemplate(copy.wokeAtLabel, {
                              km: formatNumber(person.wokeAtKm, language),
                            })
                          : copy.statusAwake
                        : copy.statusSleeping}
                    </span>
                  </div>
                  <div className={styles.colonistAction}>
                    {isAwake ? (
                      <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                        <UserCheck size={13} aria-hidden="true" />
                        {copy.statusAwake}
                      </span>
                    ) : (
                      <Button
                        variant="primary"
                        onClick={() => {
                          setActionError("");
                          setConfirmTarget(person);
                        }}
                        disabled={
                          !owner ||
                          effectivePaused ||
                          berthsFull ||
                          state.phase === "landed" ||
                          wakingId !== null
                        }
                      >
                        {copy.awakenButton}
                      </Button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {tab === "landing" && (
        <div className={`${styles.card} ${state.phase === "landed" ? styles.cardLanded : ""}`}>
          {state.phase === "in-transit" && (
            <>
              <h3 className={styles.cardTitle}>
                <Flag size={16} aria-hidden="true" />
                {copy.landingPendingTitle}
              </h3>
              <p className={styles.hintText}>
                {fillTemplate(copy.landingPendingBody, {
                  destination: destinationTitle,
                  remaining: formatNumber(state.voyage.remainingDistanceKm, language),
                })}
              </p>
              <div className={styles.actionsRow}>
                <Button disabled>{copy.landButton}</Button>
              </div>
            </>
          )}

          {state.phase === "approach-ready" && (
            <>
              <h3 className={styles.cardTitle}>
                <Flag size={16} aria-hidden="true" />
                {copy.landingReadyTitle}
              </h3>
              <p className={styles.hintText}>
                {fillTemplate(copy.landingReadyBody, {
                  destination: destinationTitle,
                  distance: formatNumber(state.voyage.distanceCoveredKm, language),
                })}
              </p>
              <div className={styles.noteField}>
                <label htmlFor="ark-landing-note">{copy.landingNoteLabel}</label>
                <textarea
                  id="ark-landing-note"
                  className={styles.noteInput}
                  maxLength={240}
                  value={landingNote}
                  placeholder={copy.landingNotePlaceholder}
                  onChange={(e) => setLandingNote(e.currentTarget.value)}
                  disabled={!owner || effectivePaused || landingBusy}
                />
              </div>
              <div className={styles.actionsRow}>
                <Button
                  variant="primary"
                  onClick={() => void handleLand()}
                  disabled={!owner || effectivePaused || landingBusy}
                >
                  <Flag size={14} aria-hidden="true" />
                  {landingBusy ? copy.landingBusy : copy.landButton}
                </Button>
              </div>
            </>
          )}

          {state.phase === "landed" && state.landingSummary && (
            <>
              <div className={styles.cardHead}>
                <h3 className={styles.cardTitle}>
                  <Flag size={16} aria-hidden="true" />
                  {copy.landedBannerTitle}
                </h3>
                <span className={`${styles.badge} ${styles.badgeSuccess}`}>{copy.phaseLanded}</span>
              </div>
              <p className={styles.hintText}>
                {fillTemplate(copy.landedBannerMeta, {
                  destination: waypointName(copy, state.landingSummary.destinationKey),
                  actor: state.landingSummary.landedBy,
                  distance: formatNumber(state.landingSummary.totalDistanceKm, language),
                  duration: formatDuration(state.landingSummary.totalActiveFlightMs),
                })}
              </p>

              <div className={styles.statsGrid}>
                <div className={styles.statTile}>
                  <span className={styles.statLabel}>{copy.landedRescuedTotal}</span>
                  <span className={styles.statValue}>{state.landingSummary.totalRescued}</span>
                </div>
                <div className={styles.statTile}>
                  <span className={styles.statLabel}>{copy.landedAwakeCount}</span>
                  <span className={styles.statValue}>{state.landingSummary.awakeAtLanding}</span>
                </div>
                <div className={styles.statTile}>
                  <span className={styles.statLabel}>{copy.landedCryoCount}</span>
                  <span className={styles.statValue}>{state.landingSummary.cryoDelivered}</span>
                </div>
              </div>

              {state.landingSummary.captainNote && (
                <div className={styles.noteBox}>
                  <strong>{copy.landedNoteLabel}:</strong> {state.landingSummary.captainNote}
                </div>
              )}

              <h4 className={styles.cardTitle}>{copy.rescuedManifestTitle}</h4>
              <div className={styles.colonistGrid}>
                {state.activeCrew.map((person) => (
                  <div key={`active-${person.id}`} className={styles.colonistCard} data-status="awake">
                    <div className={styles.colonistInfo}>
                      <span className={styles.colonistName}>{person.name}</span>
                      <span className={styles.colonistMeta}>
                        {person.podCode ? `${copy.podLabel} ${person.podCode} · ` : ""}
                        {person.roleKey
                          ? roleName(copy, person.roleKey)
                          : person.roleLabel || personKindLabel(copy, person.kind)}
                      </span>
                    </div>
                    <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                      {personKindLabel(copy, person.kind)}
                    </span>
                  </div>
                ))}
                {deliveredCryoPods.map((person) => (
                  <div key={`cryo-${person.id}`} className={styles.colonistCard} data-status="sleeping">
                    <div className={styles.colonistInfo}>
                      <span className={styles.colonistName}>{person.name}</span>
                      <span className={styles.colonistMeta}>
                        {copy.podLabel} {person.podCode} · {roleName(copy, person.roleKey)}
                      </span>
                    </div>
                    <span className={styles.badge}>{copy.statusSleeping}</span>
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      )}

      {tab === "history" && (
        <div className={styles.card}>
          {historyReversed.length === 0 ? (
            <p className={styles.hintText}>{copy.historyEmpty}</p>
          ) : (
            <ul className={styles.logList}>
              {historyReversed.map((entry) => (
                <li key={entry.id} className={styles.logItem}>
                  <span className={styles.logMeta}>
                    {fillTemplate(copy.historyAtKm, { km: formatNumber(entry.atKm, language) })}
                  </span>
                  <span className={styles.logText}>
                    {formatJourneyEntry(entry, copy, language)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
