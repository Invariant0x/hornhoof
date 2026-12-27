import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Check,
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
  errorMessage,
  hullDisplayName,
  labels,
} from "./labels";
import { finishPin, needsName, ShipNameField, startRefusal, type CheckName } from "./shipName";
import s from "./hulls.module.css";

export const HULLS_UPDATED_EVENT = "hornhoof:hulls-updated";

export function notifyHullsUpdated(state: HullStateResponse) {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent<HullStateResponse>(HULLS_UPDATED_EVENT, { detail: state }));
  }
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
          return (
            <button
              key={hull.id}
              type="button"
              className={s.choiceOption}
              aria-pressed={selected}
              data-hull-option={hull.id}
              onClick={() => onSelect(hull.id)}
            >
              <strong className={s.cardTitle}>
                {selected ? <Check size={15} /> : <Layers size={15} />}
                {name}
              </strong>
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
    retry,
    pinSelectedHull,
  };
}

/** What is done with a save: the person is asked which hull or what name, the pinning goes by itself, or nothing.
 *  The only installed hull is taken without a word; a person chooses among several, or instead of a chosen one that is gone. */
export function pinStep(at: {
  unpinned: boolean;
  unfinished: boolean;
  hulls: readonly { id: string; version: string }[];
  pending: { hullId: string; hullVersion: string } | null;
  askName: boolean;
  /** Paused with a project still to be made: the window holds the way to resume. */
  held: boolean;
  paused: boolean;
}): "choice" | "name" | "auto" | "none" {
  if (!at.unpinned && !at.unfinished) return "none";
  const [only, more] = at.hulls;
  const taken = only && !more && (!at.pending || (only.id === at.pending.hullId && only.version === at.pending.hullVersion));
  if (at.unpinned && !taken) return "choice";
  if (at.askName || at.held) return "name";
  return at.paused ? "none" : "auto";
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
  checkName,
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
  checkName?: CheckName;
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
  const [typedName, setTypedName] = useState("");
  const [badName, setBadName] = useState(false);
  // A failure that came with the window is shown first and retried only by the person.
  const autoRef = useRef(Boolean(initialErrorCode));
  const onPinnedRef = useRef(onPinned);
  onPinnedRef.current = onPinned;

  const load = useCallback(() => {
    setLoadError(null);
    setLoading(true);
    setAttempt((n) => n + 1);
  }, []);

  // From the draft only, never from the text being typed: otherwise a request would go out in the middle of a name.
  const askName = needsName({ finalizeRequired, draftName: pending?.shipName, checkName });

  /** Both buttons come here; `pinned` is given when the hull is already pinned and must not be selected again. */
  async function finish(pinned: HullStateResponse | undefined) {
    if (busy) return;
    if (paused) {
      setActionError(t.pausedNotice);
      return;
    }
    setBusy(true);
    setActionError("");
    setBadName(false);
    const outcome = await finishPin({
      asked: askName,
      typed: typedName,
      draftName: pending?.shipName,
      checkName,
      pinned,
      select: async () => {
        const next = await selectHull({
          hullId: selectedHull!.id,
          hullVersion: selectedHull!.version,
          expectedRevision: state?.revision,
        });
        setState(next);
        notifyHullsUpdated(next);
        return next;
      },
      // The pending draft is cleared and the window closed only after the project is saved.
      start: async (target, shipName) => {
        autoRef.current = true;
        await onPinnedRef.current?.(target, shipName);
      },
    });
    if (outcome === "done") {
      writePendingHullDraft(null);
      setFinalized(true);
    } else if (outcome === "badName") {
      setBadName(true);
    } else if ("startFailed" in outcome) {
      setActionError(startRefusal(outcome.startFailed, t));
    } else {
      const code = extractErrorCode(outcome.selectFailed);
      setActionError(errorMessage(code, t));
      if (
        code === "hull_not_found" ||
        code === "hull_version_mismatch" ||
        code === "revision_conflict" ||
        code === "hull_already_pinned"
      ) {
        load();
      }
    }
    setBusy(false);
  }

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

  const needsFinalize = Boolean(
    finalizeRequired && !finalized && state !== null && state.status !== "unpinned",
  );
  const needsPin = Boolean(state !== null && state.status === "unpinned");
  const hulls = state?.hulls ?? [];
  const selectedHull = useMemo(
    () => hulls.find((h) => h.id === selectedId) ?? hulls[0] ?? null,
    [hulls, selectedId],
  );
  const pendingAvailable = Boolean(
    pending && hulls.some((h) => h.id === pending.hullId && h.version === pending.hullVersion),
  );
  const step = pinStep({
    unpinned: needsPin,
    unfinished: needsFinalize,
    hulls,
    pending,
    askName,
    held: paused && finalizeRequired,
    paused,
  });
  const choice = step === "choice";

  // Without a question the hull is pinned and the project finished once, also when the server had already
  // committed POST /select (a lost response, a reload).
  useEffect(() => {
    if (!enabled || !owner || loading || busy || finalized || step !== "auto" || autoRef.current) return;
    autoRef.current = true;
    void finish(needsPin ? undefined : state!);
    // `finish` is left out: it changes on every render, and this must run once.
  }, [enabled, owner, loading, busy, finalized, step, state]);

  const asks = !loadError && (choice || step === "name");
  const blocking = enabled && owner && !finalized && (finalizeRequired || asks);

  useEffect(() => {
    onBlockingChange?.(blocking);
  }, [blocking, onBlockingChange]);

  const switchingAwayFromPending = Boolean(
    pending &&
      selectedHull &&
      (selectedHull.id !== pending.hullId || selectedHull.version !== pending.hullVersion),
  );

  if (!enabled || !owner || finalized) return null;

  const failed = loadError ?? (asks ? "" : actionError);
  if (failed) {
    return (
      <div className={s.banner} role="alert" data-testid="hull-pin-error">
        <span className={s.bannerCopy}>{failed}</span>
        <Button
          type="button"
          variant="primary"
          onClick={() => {
            autoRef.current = false;
            setActionError("");
            load();
          }}
        >
          {t.retry}
        </Button>
      </div>
    );
  }
  if (!asks) return null;

  function confirm() {
    if (!selectedHull || busy || paused) return;
    if (needsPin && switchingAwayFromPending && !switchConfirmed) return;
    void finish(needsPin ? undefined : state!);
  }

  return (
    <div className={s.gateBackdrop} data-testid="hull-pin-gate">
      <section className={s.gateDialog} role="alertdialog" aria-labelledby="hull-pin-gate-title">
        <div className={s.gateHeader}>
          <h1 id="hull-pin-gate-title" className={s.gateTitle}>
            {choice ? t.chooseStepTitle : t.shipNameLabel}
          </h1>
          <LanguageMenu />
        </div>

        {choice && (
          <>
            {pending && !pendingAvailable ? (
              <Notice error>
                {t.pinGateInterruptedMissing
                  .replace("{name}", pending.hullName)
                  .replace("{id}", pending.hullId)
                  .replace("{version}", pending.hullVersion)}
              </Notice>
            ) : (
              <p className={s.hullSummary}>{t.chooseStepLead}</p>
            )}
            <div className={s.choiceList} role="group" aria-label={t.chooseStepTitle}>
              {hulls.map((hull) => {
                const isSelected = hull.id === selectedHull?.id;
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
                    <strong className={s.cardTitle}>
                      {isSelected ? <Check size={15} /> : <Layers size={15} />}
                      {hullDisplayName(hull, language)}
                    </strong>
                  </button>
                );
              })}
            </div>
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
          </>
        )}

        {paused && <Notice>{t.pausedNotice}</Notice>}
        {actionError && <Notice error>{actionError}</Notice>}
        {askName && (
          <ShipNameField
            t={t}
            headed={!choice}
            value={typedName}
            invalid={badName}
            disabled={busy || paused}
            onChange={(value) => {
              setTypedName(value);
              setBadName(false);
            }}
            onSubmit={confirm}
          />
        )}

        <div className={s.gateActions}>
          {paused && onResume && (
            <Button type="button" variant="primary" onClick={onResume}>
              <Play size={14} />
              {t.pinGateResumeBtn}
            </Button>
          )}
          {choice && pending && !pendingAvailable && (
            <Button type="button" onClick={load} disabled={busy || loading}>
              <RefreshCw size={14} />
              {t.pinGateRecheck}
            </Button>
          )}
          <Button
            type="button"
            variant={paused ? "secondary" : "primary"}
            disabled={busy || paused || (needsPin && switchingAwayFromPending && !switchConfirmed)}
            onClick={confirm}
          >
            {busy ? t.pinGateFinalizing : t.pinGateFinalizeBtn}
          </Button>
        </div>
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
