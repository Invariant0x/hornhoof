import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  Layers,
  Play,
  RefreshCw,
  ShieldAlert,
} from "lucide-react";
import { Button, LanguageMenu, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import {
  extractErrorCode,
  fetchHullCatalog,
  fetchHullState,
  readPendingHullDraft,
  selectHull,
  writePendingHullDraft,
  type HullCatalogResponse,
  type HullManifest,
  type HullStateResponse,
  type PendingHullDraft,
} from "./client";
import {
  bowNoteLabel,
  errorMessage,
  hullDisplayName,
  hullDisplaySummary,
  labels,
  placeDisplayLabel,
  portDisplayLabel,
  starterModuleLabel,
} from "./labels";
import s from "./hulls.module.css";

export const HULLS_UPDATED_EVENT = "hornhoof:hulls-updated";

export function notifyHullsUpdated(state: HullStateResponse) {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent<HullStateResponse>(HULLS_UPDATED_EVENT, { detail: state }));
  }
}

export function HullSpecsCard({
  hull,
  compact = false,
  showSingleHint = false,
}: {
  hull: HullManifest;
  compact?: boolean;
  showSingleHint?: boolean;
}) {
  const { language } = useLocale();
  const t = useCopy(labels);
  const name = hullDisplayName(hull, language);
  const bow = bowNoteLabel(hull.bowNoteKey, t);
  const dims = hull.starterModule.dimensionsMeters;

  return (
    <div className={compact ? s.compactBox : s.card} data-testid="hull-specs-card">
      <div className={s.compactHead}>
        <span className={s.compactTitle}>
          {t.hullLabel}: {name}
        </span>
        <span className={`${s.badge} ${hull.builtIn ? s.badgeAccent : s.badgeOk}`}>
          v{hull.version} · {hull.builtIn ? t.builtInBadge : t.extraBadge}
        </span>
      </div>

      <div className={s.specSection}>
        <span className={s.specHeading}>{t.starterModuleLabel}</span>
        <ul className={s.chipList}>
          <li className={s.chip}>
            <span>{starterModuleLabel(hull.starterModule, t)}</span>
            {dims && (
              <span className={s.chipMuted}>
                {dims.width.toFixed(1)}×{dims.depth.toFixed(1)} {t.dimensionsUnit}
              </span>
            )}
          </li>
          <li className={s.chip}>
            <span className={s.chipMuted}>{t.capacityLabel}:</span>
            <span>
              {hull.maxModules} {t.moduleUnit}
            </span>
          </li>
        </ul>
      </div>

      <div className={s.specSection}>
        <span className={s.specHeading}>
          {t.portsLabel} ({hull.ports.length})
        </span>
        <ul className={s.chipList}>
          {hull.ports.map((port) => (
            <li key={port.id} className={s.chip}>
              <span>{portDisplayLabel(port, t)}</span>
              <span className={s.chipMuted}>{t.sides[port.side] ?? port.side}</span>
            </li>
          ))}
          {bow && (
            <li className={s.chip}>
              <span className={s.chipMuted}>{bow}</span>
            </li>
          )}
        </ul>
      </div>

      <div className={s.specSection}>
        <span className={s.specHeading}>{t.placesLabel}</span>
        <ul className={s.chipList}>
          {hull.places.map((place) => (
            <li key={place.id} className={s.chip}>
              <span>
                {place.count}× {placeDisplayLabel(place, t)}
              </span>
              <span className={s.chipMuted}>{t.placeKinds[place.kind] ?? place.kind}</span>
            </li>
          ))}
        </ul>
      </div>

      {showSingleHint && <p className={s.compactHint}>{t.noExtraChoiceHint}</p>}
    </div>
  );
}

export function HullChoiceStep({
  hulls,
  selectedId,
  onSelect,
  onBack,
  onNext,
}: {
  hulls: readonly HullManifest[];
  selectedId: string;
  onSelect: (hullId: string) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const { language } = useLocale();
  const t = useCopy(labels);

  return (
    <div className={s.choiceWrap} data-testid="hull-choice-step">
      <p className={s.choiceLead}>{t.chooseStepLead}</p>
      <div className={s.choiceList} role="group" aria-label={t.chooseStepTitle}>
        {hulls.map((hull) => {
          const selected = hull.id === selectedId;
          const name = hullDisplayName(hull, language);
          const summary = hullDisplaySummary(hull, language);
          const bow = bowNoteLabel(hull.bowNoteKey, t);
          return (
            <button
              key={hull.id}
              type="button"
              className={s.choiceOption}
              aria-pressed={selected}
              data-hull-option={hull.id}
              onClick={() => onSelect(hull.id)}
            >
              <div className={s.cardHead}>
                <strong className={s.cardTitle}>
                  <Layers size={15} />
                  {name}
                </strong>
                <span className={`${s.badge} ${selected ? s.badgeAccent : ""}`}>
                  {selected && <Check size={12} />}
                  v{hull.version} · {selected ? t.selectedBadge : hull.builtIn ? t.builtInBadge : t.extraBadge}
                </span>
              </div>
              {summary && <p className={s.hullSummary}>{summary}</p>}
              <div className={s.specSection}>
                <span className={s.specHeading}>{t.starterModuleLabel}</span>
                <ul className={s.chipList}>
                  <li className={s.chip}>{starterModuleLabel(hull.starterModule, t)}</li>
                  <li className={s.chip}>
                    {hull.maxModules} {t.moduleUnit}
                  </li>
                </ul>
              </div>
              <div className={s.specSection}>
                <span className={s.specHeading}>
                  {t.portsLabel} ({hull.ports.length})
                </span>
                <ul className={s.chipList}>
                  {hull.ports.map((port) => (
                    <li key={port.id} className={s.chip}>
                      {portDisplayLabel(port, t)}
                    </li>
                  ))}
                  {bow && (
                    <li className={s.chip}>
                      <span className={s.chipMuted}>{bow}</span>
                    </li>
                  )}
                </ul>
              </div>
              <div className={s.specSection}>
                <span className={s.specHeading}>{t.placesLabel}</span>
                <ul className={s.chipList}>
                  {hull.places.map((place) => (
                    <li key={place.id} className={s.chip}>
                      {place.count}× {placeDisplayLabel(place, t)}
                    </li>
                  ))}
                </ul>
              </div>
            </button>
          );
        })}
      </div>
      <div className={s.choiceActions}>
        <Button type="button" onClick={onBack}>
          <ArrowLeft />
          {t.back}
        </Button>
        <Button type="button" variant="primary" onClick={onNext}>
          {t.continueBtn}
          <ArrowRight />
        </Button>
      </div>
    </div>
  );
}

export function HullCatalogError({
  error,
  onRetry,
}: {
  error: string;
  onRetry: () => void;
}) {
  const t = useCopy(labels);
  return (
    <div className={s.gateBackdrop} data-testid="hull-catalog-error">
      <section className={s.gateDialog} role="alertdialog" aria-labelledby="hull-cat-err-title">
        <div className={s.gateHeader}>
          <h1 id="hull-cat-err-title" className={s.gateTitle}>
            <ShieldAlert size={19} />
            {t.catalogLoadErrorTitle}
          </h1>
          <LanguageMenu />
        </div>
        <p className={s.hullSummary}>{t.catalogLoadErrorBody}</p>
        {error && <Notice error>{error}</Notice>}
        <div className={s.gateActions}>
          <Button type="button" variant="primary" onClick={onRetry}>
            <RefreshCw size={15} />
            {t.retry}
          </Button>
        </div>
      </section>
    </div>
  );
}

export type OnboardingExtraStep = {
  title: string;
  render: (back: () => void, next: () => void) => ReactNode;
};

export type OnboardingHullsStatus = "idle" | "loading" | "ready" | "error";

export function useOnboardingHulls(enabled: boolean) {
  const t = useCopy(labels);
  const [catalog, setCatalog] = useState<HullCatalogResponse | null>(null);
  const [errorCode, setErrorCode] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    const controller = new AbortController();
    fetchHullCatalog(controller.signal)
      .then((res) => {
        if (!alive) return;
        if (!Array.isArray(res.hulls) || res.hulls.length === 0) {
          setCatalog(null);
          setErrorCode("default");
          return;
        }
        setCatalog(res);
        setErrorCode(null);
        setSelectedId((prev) => {
          if (prev && res.hulls.some((h) => h.id === prev)) return prev;
          const draft = readPendingHullDraft();
          if (draft && res.hulls.some((h) => h.id === draft.hullId && h.version === draft.hullVersion)) {
            return draft.hullId;
          }
          return res.defaultHullId || res.hulls[0]?.id || null;
        });
      })
      .catch((err) => {
        if (!alive || controller.signal.aborted) return;
        setCatalog(null);
        setErrorCode(extractErrorCode(err) ?? "default");
      });
    return () => {
      alive = false;
      controller.abort();
    };
  }, [enabled, attempt]);

  const retry = useCallback(() => {
    setCatalog(null);
    setErrorCode(null);
    setAttempt((n) => n + 1);
  }, []);

  const status: OnboardingHullsStatus = !enabled
    ? "idle"
    : errorCode !== null
      ? "error"
      : catalog === null
        ? "loading"
        : "ready";

  const hulls = catalog?.hulls ?? [];
  const selectedHull = useMemo(
    () => hulls.find((h) => h.id === selectedId) ?? hulls[0] ?? null,
    [hulls, selectedId],
  );
  const requiresChoice = hulls.length > 1;

  const extraStep: OnboardingExtraStep | undefined =
    status === "ready" && requiresChoice && selectedHull
      ? {
          title: t.chooseStepTitle,
          render: (back, next) => (
            <HullChoiceStep
              hulls={hulls}
              selectedId={selectedHull.id}
              onSelect={setSelectedId}
              onBack={back}
              onNext={next}
            />
          ),
        }
      : undefined;

  const shipDetails =
    status === "ready" && selectedHull ? (
      <HullSpecsCard hull={selectedHull} compact showSingleHint={!requiresChoice} />
    ) : null;

  // Keeps PendingHullDraft alive until the caller confirms the full project snapshot is saved.
  async function pinSelectedHull(shipName?: string): Promise<HullStateResponse> {
    if (!selectedHull) {
      throw new Error(t.errors.default);
    }
    writePendingHullDraft({
      hullId: selectedHull.id,
      hullVersion: selectedHull.version,
      hullName: selectedHull.name,
      ...(shipName ? { shipName } : {}),
    });
    const res = await selectHull({
      hullId: selectedHull.id,
      hullVersion: selectedHull.version,
    });
    notifyHullsUpdated(res);
    return res;
  }

  return {
    status,
    error: errorCode ? errorMessage(errorCode, t) : "",
    loadingText: t.loading,
    hulls,
    selectedHull,
    requiresChoice,
    extraStep,
    shipDetails,
    retry,
    pinSelectedHull,
  };
}

export function HullPinGate({
  enabled,
  owner,
  paused = false,
  onResume,
  finalizeRequired = false,
  initialPending,
  initialErrorCode,
  onBlockingChange,
  onPinned,
}: {
  enabled: boolean;
  owner: boolean;
  paused?: boolean;
  onResume?: () => void;
  finalizeRequired?: boolean;
  initialPending?: PendingHullDraft | null;
  initialErrorCode?: string;
  onBlockingChange?: (blocking: boolean) => void;
  onPinned?: (state: HullStateResponse, shipName?: string) => Promise<void> | void;
}) {
  const { language } = useLocale();
  const t = useCopy(labels);
  const [state, setState] = useState<HullStateResponse | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loading, setLoading] = useState(enabled);
  const [pending] = useState<PendingHullDraft | null>(() => initialPending ?? readPendingHullDraft());
  const [selectedId, setSelectedId] = useState<string | null>(initialPending?.hullId ?? null);
  const [switchConfirmed, setSwitchConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [finalized, setFinalized] = useState(false);
  const [actionError, setActionError] = useState<string>(
    initialErrorCode ? errorMessage(initialErrorCode, t) : "",
  );
  const [attempt, setAttempt] = useState(0);
  const autoFinalizedRef = useRef(false);
  const onPinnedRef = useRef(onPinned);
  onPinnedRef.current = onPinned;

  const load = useCallback(() => {
    setLoadError(null);
    setLoading(true);
    setAttempt((n) => n + 1);
  }, []);

  const runFinalize = useCallback(
    async (targetState: HullStateResponse) => {
      if (paused) {
        setActionError(t.pausedNotice);
        return;
      }
      setBusy(true);
      setActionError("");
      try {
        await onPinnedRef.current?.(targetState, pending?.shipName);
        writePendingHullDraft(null);
        setFinalized(true);
      } catch (err) {
        const code = extractErrorCode(err);
        setActionError(code ? errorMessage(code, t) : t.pinGateFinalizeFailed);
      } finally {
        setBusy(false);
      }
    },
    [paused, pending?.shipName, t],
  );

  useEffect(() => {
    if (!enabled) {
      onBlockingChange?.(false);
      return;
    }
    let alive = true;
    const controller = new AbortController();
    setLoading(true);
    fetchHullState(controller.signal)
      .then((res) => {
        if (!alive) return;
        setState(res);
        setLoadError(null);
        notifyHullsUpdated(res);
        if (res.status === "unpinned") {
          const matchingPending = pending
            ? res.hulls.find((h) => h.id === pending.hullId && h.version === pending.hullVersion)
            : undefined;
          setSelectedId((prev) => {
            if (matchingPending) return matchingPending.id;
            if (prev && res.hulls.some((h) => h.id === prev)) return prev;
            return res.hulls[0]?.id ?? null;
          });
        } else if (!finalizeRequired) {
          writePendingHullDraft(null);
        }
      })
      .catch((err) => {
        if (!alive || controller.signal.aborted) return;
        setLoadError(errorMessage(extractErrorCode(err), t));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
      controller.abort();
    };
  }, [enabled, attempt, pending, finalizeRequired, onBlockingChange, t]);

  // When the server already committed POST /select (e.g., lost HTTP response or reload before
  // project initialization finished), complete onPinned once automatically when not paused.
  useEffect(() => {
    if (
      !enabled ||
      !owner ||
      paused ||
      loading ||
      busy ||
      finalized ||
      !finalizeRequired ||
      !state ||
      state.status === "unpinned" ||
      autoFinalizedRef.current
    ) {
      return;
    }
    autoFinalizedRef.current = true;
    void runFinalize(state);
  }, [enabled, owner, paused, loading, busy, finalized, finalizeRequired, state, runFinalize]);

  const needsFinalize = Boolean(
    finalizeRequired && !finalized && state !== null && state.status !== "unpinned",
  );
  const needsPin = Boolean(state !== null && state.status === "unpinned");
  const blocking =
    enabled && owner && !finalized && (loading || loadError !== null || needsPin || needsFinalize);

  useEffect(() => {
    onBlockingChange?.(blocking);
  }, [blocking, onBlockingChange]);

  const hulls = state?.hulls ?? [];
  const selectedHull = useMemo(
    () => hulls.find((h) => h.id === selectedId) ?? hulls[0] ?? null,
    [hulls, selectedId],
  );
  const pendingAvailable = Boolean(
    pending && hulls.some((h) => h.id === pending.hullId && h.version === pending.hullVersion),
  );
  const switchingAwayFromPending = Boolean(
    pending &&
      selectedHull &&
      (selectedHull.id !== pending.hullId || selectedHull.version !== pending.hullVersion),
  );

  if (!enabled || !owner || !blocking) return null;

  async function confirmPin() {
    if (!selectedHull || busy || paused) return;
    if (switchingAwayFromPending && !switchConfirmed) return;
    setBusy(true);
    setActionError("");
    try {
      const next = await selectHull({
        hullId: selectedHull.id,
        hullVersion: selectedHull.version,
        expectedRevision: state?.revision,
      });
      setState(next);
      notifyHullsUpdated(next);
      // Wait for onPinned (e.g. project snapshot initialization) BEFORE clearing pending draft or closing gate.
      try {
        await onPinnedRef.current?.(next, pending?.shipName);
        writePendingHullDraft(null);
        setFinalized(true);
      } catch (finalizeErr) {
        const code = extractErrorCode(finalizeErr);
        autoFinalizedRef.current = true;
        setActionError(code ? errorMessage(code, t) : t.pinGateFinalizeFailed);
      }
    } catch (err) {
      const code = extractErrorCode(err);
      setActionError(errorMessage(code, t));
      if (
        code === "hull_not_found" ||
        code === "hull_version_mismatch" ||
        code === "revision_conflict" ||
        code === "hull_already_pinned"
      ) {
        load();
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={s.gateBackdrop} data-testid="hull-pin-gate">
      <section className={s.gateDialog} role="alertdialog" aria-labelledby="hull-pin-gate-title">
        <div className={s.gateHeader}>
          <h1 id="hull-pin-gate-title" className={s.gateTitle}>
            {needsFinalize ? (
              <CheckCircle2 size={19} />
            ) : pending && !pendingAvailable ? (
              <ShieldAlert size={19} />
            ) : (
              <Layers size={19} />
            )}
            {needsFinalize ? t.pinGateFinalizeTitle : t.pinGateTitle}
          </h1>
          <LanguageMenu />
        </div>

        {loading && !state && (
          <p className={s.hullSummary} role="status">
            {t.loading}
          </p>
        )}

        {loadError && (
          <>
            <p className={s.hullSummary}>{t.catalogLoadErrorBody}</p>
            <Notice error>{loadError}</Notice>
            <div className={s.gateActions}>
              <Button type="button" variant="primary" onClick={load}>
                <RefreshCw size={15} />
                {t.retry}
              </Button>
            </div>
          </>
        )}

        {!loadError && needsFinalize && state && (
          <>
            {state.binding && (
              <p className={s.hullSummary}>
                {t.pinGateFinalizeBody
                  .replace("{name}", state.binding.hullName)
                  .replace("{id}", state.binding.hullId)
                  .replace("{version}", state.binding.hullVersion)}
              </p>
            )}
            {paused && <Notice>{t.pausedNotice}</Notice>}
            {actionError && <Notice error>{actionError}</Notice>}
            <div className={s.gateActions}>
              {paused && onResume && (
                <Button type="button" variant="primary" onClick={onResume}>
                  <Play size={14} />
                  {t.pinGateResumeBtn}
                </Button>
              )}
              <Button
                type="button"
                variant={paused ? "secondary" : "primary"}
                disabled={busy || paused}
                onClick={() => void runFinalize(state)}
              >
                {busy ? t.pinGateFinalizing : t.pinGateFinalizeBtn}
              </Button>
            </div>
          </>
        )}

        {!loadError && needsPin && state && (
          <>
            {pending ? (
              pendingAvailable ? (
                <p className={s.hullSummary}>
                  {t.pinGateInterruptedLead
                    .replace("{name}", pending.hullName)
                    .replace("{id}", pending.hullId)
                    .replace("{version}", pending.hullVersion)}
                </p>
              ) : (
                <Notice error>
                  {t.pinGateInterruptedMissing
                    .replace("{name}", pending.hullName)
                    .replace("{id}", pending.hullId)
                    .replace("{version}", pending.hullVersion)}
                </Notice>
              )
            ) : (
              <p className={s.hullSummary}>{t.pinGateUpgradeLead}</p>
            )}

            {paused && <Notice>{t.pausedNotice}</Notice>}
            {actionError && <Notice error>{actionError}</Notice>}

            {hulls.length > 1 ? (
              <div className={s.choiceList} role="group" aria-label={t.chooseStepTitle}>
                {hulls.map((hull) => {
                  const isSelected = hull.id === selectedHull?.id;
                  const name = hullDisplayName(hull, language);
                  const bow = bowNoteLabel(hull.bowNoteKey, t);
                  return (
                    <button
                      key={hull.id}
                      type="button"
                      className={s.choiceOption}
                      aria-pressed={isSelected}
                      data-gate-hull-option={hull.id}
                      disabled={busy || paused}
                      onClick={() => {
                        setSelectedId(hull.id);
                        setSwitchConfirmed(false);
                        setActionError("");
                      }}
                    >
                      <div className={s.cardHead}>
                        <strong className={s.cardTitle}>
                          <Layers size={15} />
                          {name}
                        </strong>
                        <span className={`${s.badge} ${isSelected ? s.badgeAccent : ""}`}>
                          {isSelected && <Check size={12} />}
                          v{hull.version} · {isSelected ? t.selectedBadge : hull.builtIn ? t.builtInBadge : t.extraBadge}
                        </span>
                      </div>
                      <div className={s.specSection}>
                        <ul className={s.chipList}>
                          <li className={s.chip}>{starterModuleLabel(hull.starterModule, t)}</li>
                          <li className={s.chip}>
                            {t.portsLabel}: {hull.ports.length}
                          </li>
                          {bow && (
                            <li className={s.chip}>
                              <span className={s.chipMuted}>{bow}</span>
                            </li>
                          )}
                        </ul>
                      </div>
                    </button>
                  );
                })}
              </div>
            ) : (
              selectedHull && <HullSpecsCard hull={selectedHull} compact />
            )}

            {switchingAwayFromPending && selectedHull && pending && (
              <label className={s.checkboxRow}>
                <input
                  type="checkbox"
                  checked={switchConfirmed}
                  disabled={busy || paused}
                  onChange={(e) => setSwitchConfirmed(e.target.checked)}
                />
                <span>
                  {t.pinGateConfirmSwitch
                    .replace("{target}", hullDisplayName(selectedHull, language))
                    .replace("{previous}", pending.hullName)}
                </span>
              </label>
            )}

            <div className={s.gateActions}>
              {paused && onResume && (
                <Button type="button" variant="primary" onClick={onResume}>
                  <Play size={14} />
                  {t.pinGateResumeBtn}
                </Button>
              )}
              <Button type="button" onClick={load} disabled={busy || loading}>
                <RefreshCw size={14} />
                {t.pinGateRecheck}
              </Button>
              <Button
                type="button"
                variant={paused ? "secondary" : "primary"}
                disabled={
                  busy ||
                  paused ||
                  !selectedHull ||
                  (switchingAwayFromPending && !switchConfirmed)
                }
                onClick={() => void confirmPin()}
              >
                {busy
                  ? t.pinning
                  : pending &&
                      selectedHull &&
                      selectedHull.id === pending.hullId &&
                      selectedHull.version === pending.hullVersion
                    ? t.pinGateRetrySelected
                        .replace("{name}", hullDisplayName(selectedHull, language))
                        .replace("{version}", selectedHull.version)
                    : t.pinGateConfirmBtn}
              </Button>
            </div>
          </>
        )}
      </section>
    </div>
  );
}

export function HullIntegrityBanner({
  enabled,
  hidden = false,
  onOpen,
}: {
  enabled: boolean;
  hidden?: boolean;
  onOpen: () => void;
}) {
  const t = useCopy(labels);
  const [state, setState] = useState<HullStateResponse | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);

  useEffect(() => {
    if (!enabled) return;
    const syncMenu = () => {
      setMenuOpen(
        Boolean(document.querySelector('header [aria-haspopup="dialog"][aria-expanded="true"]')),
      );
    };
    syncMenu();
    const observer = new MutationObserver(syncMenu);
    observer.observe(document.body, {
      subtree: true,
      attributes: true,
      attributeFilter: ["aria-expanded"],
    });
    return () => observer.disconnect();
  }, [enabled]);

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    const controller = new AbortController();
    fetchHullState(controller.signal)
      .then((res) => {
        if (alive) setState(res);
      })
      .catch(() => {
        // Handled explicitly in HullPinGate / Hull screen.
      });
    const onUpdated = (event: Event) => {
      const detail = (event as CustomEvent<HullStateResponse>).detail;
      if (detail) setState(detail);
    };
    window.addEventListener(HULLS_UPDATED_EVENT, onUpdated);
    return () => {
      alive = false;
      controller.abort();
      window.removeEventListener(HULLS_UPDATED_EVENT, onUpdated);
    };
  }, [enabled]);

  if (
    hidden ||
    menuOpen ||
    !state ||
    !state.binding ||
    (state.status !== "missing" && state.status !== "version-mismatch")
  ) {
    return null;
  }

  const isMissing = state.status === "missing";
  const title = isMissing ? t.missingBannerTitle : t.mismatchBannerTitle;
  const body = isMissing
    ? t.missingBannerBody
        .replace("{name}", state.binding.hullName)
        .replace("{id}", state.binding.hullId)
        .replace("{version}", state.binding.hullVersion)
    : t.mismatchBannerBody
        .replace("{name}", state.binding.hullName)
        .replace("{expected}", state.binding.hullVersion)
        .replace("{installed}", state.installedVersion ?? "?");

  return (
    <div className={s.banner} role="alert" data-testid="hull-integrity-banner">
      <div className={s.bannerCopy}>
        <AlertTriangle size={18} />
        <div>
          <div className={s.bannerTitle}>{title}</div>
          <div className={s.bannerText}>{body}</div>
        </div>
      </div>
      <Button type="button" variant="primary" onClick={onOpen}>
        {t.openHullsBtn}
      </Button>
    </div>
  );
}
