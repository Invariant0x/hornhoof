import { useEffect, useMemo, useRef, useState } from "react";
import { Compass, RefreshCw, Shield, Snowflake, UserCheck, Users } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Notice, useViewState } from "#controls";
import { fillTemplate, formatNumber, useCopy, useLocale } from "#locale";
import {
  awakenColonist,
  extractErrorCode,
  fetchArkState,
  type ArkState,
  type CryoColonist,
} from "./client";
import {
  arkCopy,
  errorMessage,
  formatDuration,
  formatJourneyEntry,
  personKindLabel,
  roleName,
} from "./labels";
import styles from "./ark.module.css";

export type ArkProps = Partial<Feature> & {
  paused?: boolean;
  owner?: boolean;
  hosted?: boolean;
  initialState?: ArkState;
};

type ArkTab = "archive" | "history";
type ColonistFilter = "all" | "sleeping" | "awake";

export default function ArkView({
  paused = false,
  owner = true,
  initialState,
}: ArkProps) {
  const { language } = useLocale();
  const copy = useCopy(arkCopy);

  const [actionError, setActionError] = useState("");
  const [feedback, setFeedback] = useState("");
  const [tab, setTab] = useState<ArkTab>("archive");
  const [filter, setFilter] = useState<ColonistFilter>("all");
  const [confirmTarget, setConfirmTarget] = useState<CryoColonist | null>(null);
  const [wakingId, setWakingId] = useState<string | null>(null);
  const wakeSeq = useRef(0);

  const { state, setState, loading, loadError, loadState } = useViewState(
    initialState, fetchArkState, copy.loadFailed,
  );
  const effectivePaused = paused || Boolean(state?.paused);

  useEffect(() => {
    if (initialState || !state || effectivePaused) return;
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
        code === "no_free_berth"
      ) {
        void loadState(true);
      }
    } finally {
      setWakingId(null);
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

  return (
    <section className={styles.shell} aria-label={copy.title} data-testid="ark-panel">
      <header className={styles.header}>
        <div className={styles.headerText}>
          <h2>{copy.title}</h2>
        </div>
        <div className={styles.headerActions}>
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
        <article className={`${styles.card} ${styles.cardAccent}`}>
          <div className={styles.cardHead}>
            <h3 className={styles.cardTitle}>
              <Compass size={16} aria-hidden="true" />
              {copy.voyageTitle}
            </h3>
            <span className={styles.badge}>
              {fillTemplate(copy.speedBadge, { speed: state.voyage.speedKmPerSec })}
            </span>
          </div>

          <div className={styles.flightStats}>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.coveredLabel}</span>
              <span className={styles.statValue} data-testid="ark-distance">
                {formatNumber(state.voyage.distanceCoveredKm, language)} {copy.kmUnit}
              </span>
            </div>
            <div className={styles.statTile}>
              <span className={styles.statLabel}>{copy.flightTimeLabel}</span>
              <span className={styles.statValue} data-testid="ark-flight-time">
                {formatDuration(state.voyage.activeFlightMs)}
              </span>
            </div>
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
              const isSleeping = person.status === "sleeping";
              const statusLabel = isAwake
                ? typeof person.wokeAtKm === "number"
                  ? fillTemplate(copy.wokeAtLabel, {
                      km: formatNumber(person.wokeAtKm, language),
                    })
                  : copy.statusAwake
                : isSleeping
                  ? copy.statusSleeping
                  : person.status === "exiled"
                    ? copy.statusExiled
                    : copy.statusDeceased;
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
                    <span className={styles.colonistMeta}>{statusLabel}</span>
                  </div>
                  <div className={styles.colonistAction}>
                    {isAwake ? (
                      <span className={`${styles.badge} ${styles.badgeSuccess}`}>
                        <UserCheck size={13} aria-hidden="true" />
                        {copy.statusAwake}
                      </span>
                    ) : isSleeping ? (
                      <Button
                        variant="primary"
                        onClick={() => {
                          setActionError("");
                          setConfirmTarget(person);
                        }}
                        disabled={!owner || effectivePaused || berthsFull || wakingId !== null}
                      >
                        {copy.awakenButton}
                      </Button>
                    ) : (
                      <span className={styles.badge}>
                        {person.status === "exiled" ? copy.statusExiled : copy.statusDeceased}
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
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
