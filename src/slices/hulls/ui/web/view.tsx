import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertTriangle, CheckCircle2, Layers, RefreshCw, ShieldAlert } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import {
  extractErrorCode,
  fetchHullState,
  recoverHull,
  selectHull,
  writePendingHullDraft,
  type HullStateResponse,
} from "./client";
import {
  bowNoteLabel,
  errorMessage,
  formatEventSummary,
  hullDisplayName,
  hullDisplaySummary,
  labels,
  placeDisplayLabel,
  portDisplayLabel,
  starterModuleLabel,
} from "./labels";
import { HullSpecsCard, notifyHullsUpdated } from "./onboarding";
import s from "./hulls.module.css";

type Props = Partial<Feature> & {
  paused?: boolean;
  owner?: boolean;
  hosted?: boolean;
  initialState?: HullStateResponse;
};

export default function View({ paused = false, owner = true, hosted = true, initialState }: Props) {
  const { language } = useLocale();
  const t = useCopy(labels);
  const [state, setState] = useState<HullStateResponse | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState && hosted);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [toast, setToast] = useState("");

  const [pinTargetId, setPinTargetId] = useState<string>(initialState?.hulls[0]?.id ?? "");
  const [recoverTargetId, setRecoverTargetId] = useState<string>(initialState?.hulls[0]?.id ?? "");
  const [recoverConfirmed, setRecoverConfirmed] = useState(false);

  const load = useCallback(async () => {
    if (!hosted) return;
    setLoading(true);
    setError("");
    try {
      const next = await fetchHullState();
      setState(next);
      notifyHullsUpdated(next);
      const firstId = next.hulls[0]?.id ?? "";
      setPinTargetId((prev) => (next.hulls.some((h) => h.id === prev) ? prev : firstId));
      setRecoverTargetId((prev) => (next.hulls.some((h) => h.id === prev) ? prev : firstId));
      setRecoverConfirmed(false);
    } catch (err) {
      setError(errorMessage(extractErrorCode(err), t));
    } finally {
      setLoading(false);
    }
  }, [hosted, t]);

  useEffect(() => {
    if (hosted && !initialState) {
      void load();
    }
  }, [hosted, initialState, load]);

  const canMutate = hosted && owner && !paused && !busy;

  const pinTarget = useMemo(
    () => state?.hulls.find((h) => h.id === pinTargetId) ?? state?.hulls[0],
    [state, pinTargetId],
  );
  const recoverTarget = useMemo(
    () => state?.hulls.find((h) => h.id === recoverTargetId) ?? state?.hulls[0],
    [state, recoverTargetId],
  );

  async function handlePin() {
    if (!state || !pinTarget || !canMutate) return;
    setBusy(true);
    setError("");
    setToast("");
    try {
      const next = await selectHull({
        hullId: pinTarget.id,
        hullVersion: pinTarget.version,
        expectedRevision: state.revision,
      });
      writePendingHullDraft(null);
      setState(next);
      notifyHullsUpdated(next);
      setToast(
        t.pinnedToast
          .replace("{name}", hullDisplayName(pinTarget, language))
          .replace("{version}", pinTarget.version),
      );
    } catch (err) {
      setError(errorMessage(extractErrorCode(err), t));
    } finally {
      setBusy(false);
    }
  }

  async function handleRecover() {
    if (!state || !state.binding || !recoverTarget || !recoverConfirmed || !canMutate) return;
    setBusy(true);
    setError("");
    setToast("");
    try {
      const next = await recoverHull({
        confirmHullId: state.binding.hullId,
        targetHullId: recoverTarget.id,
        targetHullVersion: recoverTarget.version,
        expectedRevision: state.revision,
      });
      setState(next);
      notifyHullsUpdated(next);
      setRecoverConfirmed(false);
      setToast(
        t.recoveredToast
          .replace("{name}", hullDisplayName(recoverTarget, language))
          .replace("{version}", recoverTarget.version),
      );
    } catch (err) {
      setError(errorMessage(extractErrorCode(err), t));
    } finally {
      setBusy(false);
    }
  }

  if (!hosted && !state) {
    return (
      <div className={s.root}>
        <Notice>{t.offlineNotice}</Notice>
      </div>
    );
  }

  if (loading && !state) {
    return (
      <div className={s.root} role="status">
        {t.loading}
      </div>
    );
  }

  if (!state) {
    return (
      <div className={s.root}>
        {error && <Notice error>{error}</Notice>}
        <Button type="button" onClick={() => void load()}>
          <RefreshCw size={15} />
          {t.refresh}
        </Button>
      </div>
    );
  }

  const statusBadgeClass =
    state.status === "matched"
      ? s.badgeOk
      : state.status === "missing"
        ? s.badgeDanger
        : s.badgeWarn;
  const isBroken = state.status === "missing" || state.status === "version-mismatch";

  return (
    <div className={s.root} data-testid="hulls-screen">
      <header className={s.header}>
        <div className={s.headerText}>
          <h2 className={s.title}>{t.title}</h2>
          <p className={s.subtitle}>{t.subtitle}</p>
        </div>
        <div className={s.headerActions}>
          <span className={`${s.badge} ${statusBadgeClass}`} data-testid="hull-status-badge">
            {state.status === "matched" ? (
              <CheckCircle2 size={13} />
            ) : isBroken ? (
              <ShieldAlert size={13} />
            ) : (
              <AlertTriangle size={13} />
            )}
            {t.statusLabels[state.status]}
          </span>
          {hosted && (
            <Button type="button" onClick={() => void load()} disabled={loading || busy}>
              <RefreshCw size={14} />
              {t.refresh}
            </Button>
          )}
        </div>
      </header>

      {paused && <Notice>{t.pausedNotice}</Notice>}
      {!owner && <Notice>{t.readOnlyNotice}</Notice>}
      {error && <Notice error>{error}</Notice>}
      {toast && <Notice>{toast}</Notice>}

      {/* Missing or version-mismatched hull integrity diagnostic & explicit recovery */}
      {isBroken && state.binding && (
        <section
          className={`${s.card} ${state.status === "missing" ? s.cardDanger : s.cardWarn}`}
          role="alert"
          data-testid="hull-integrity-alert"
        >
          <div className={s.cardHead}>
            <h3 className={s.cardTitle}>
              <ShieldAlert size={17} />
              {state.status === "missing" ? t.missingTitle : t.mismatchTitle}
            </h3>
            <span className={`${s.badge} ${statusBadgeClass}`}>
              {state.binding.hullId} · v{state.binding.hullVersion}
            </span>
          </div>
          <p className={s.hullSummary}>
            {state.status === "missing"
              ? t.missingBody
                  .replace("{name}", state.binding.hullName)
                  .replace("{id}", state.binding.hullId)
                  .replace("{version}", state.binding.hullVersion)
              : t.mismatchBody
                  .replace("{name}", state.binding.hullName)
                  .replace("{id}", state.binding.hullId)
                  .replace("{expected}", state.binding.hullVersion)
                  .replace("{installed}", state.installedVersion ?? "?")}
          </p>
          <p className={s.compactHint}>{t.restoreHint}</p>

          <div className={s.metaGrid}>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.idLabel}</span>
              <span className={s.metaValue}>{state.binding.hullId}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.versionLabel}</span>
              <span className={s.metaValue}>v{state.binding.hullVersion}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.starterModuleLabel}</span>
              <span className={s.metaValue}>{state.binding.starterModuleCode}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.portsLabel}</span>
              <span className={s.metaValue}>{state.binding.portCount}</span>
            </div>
          </div>

          <div className={s.recoveryBox}>
            <h4 className={s.cardTitle}>{t.recoveryHeading}</h4>
            <p className={s.hullSummary}>
              {t.recoveryLead.replace("{id}", state.binding.hullId)}
            </p>
            <label className={s.fieldRow}>
              <span className={s.fieldLabel}>{t.recoveryTargetLabel}</span>
              <select
                className={s.select}
                value={recoverTarget?.id ?? ""}
                disabled={!canMutate}
                onChange={(e) => setRecoverTargetId(e.target.value)}
              >
                {state.hulls.map((hull) => (
                  <option key={hull.id} value={hull.id}>
                    {hullDisplayName(hull, language)} ({hull.id} · v{hull.version})
                  </option>
                ))}
              </select>
            </label>
            <label className={s.checkboxRow}>
              <input
                type="checkbox"
                checked={recoverConfirmed}
                disabled={!canMutate}
                onChange={(e) => setRecoverConfirmed(e.target.checked)}
              />
              <span>
                {t.recoveryConfirmCheck
                  .replace("{id}", state.binding.hullId)
                  .replace("{version}", state.binding.hullVersion)}
              </span>
            </label>
            <div className={s.actionBar}>
              <Button
                type="button"
                variant="primary"
                disabled={!canMutate || !recoverConfirmed || !recoverTarget}
                onClick={() => void handleRecover()}
              >
                {busy ? t.recovering : t.recoveryConfirmBtn}
              </Button>
            </div>
          </div>
        </section>
      )}

      {/* Unpinned legacy save */}
      {state.status === "unpinned" && (
        <section className={`${s.card} ${s.cardWarn}`} data-testid="hull-unpinned-card">
          <div className={s.cardHead}>
            <h3 className={s.cardTitle}>
              <AlertTriangle size={16} />
              {t.unpinnedTitle}
            </h3>
          </div>
          <p className={s.hullSummary}>{t.unpinnedBody}</p>
          {state.hulls.length > 1 && (
            <label className={s.fieldRow}>
              <span className={s.fieldLabel}>{t.hullLabel}</span>
              <select
                className={s.select}
                value={pinTarget?.id ?? ""}
                disabled={!canMutate}
                onChange={(e) => setPinTargetId(e.target.value)}
              >
                {state.hulls.map((hull) => (
                  <option key={hull.id} value={hull.id}>
                    {hullDisplayName(hull, language)} ({hull.id} · v{hull.version})
                  </option>
                ))}
              </select>
            </label>
          )}
          <div className={s.actionBar}>
            <Button
              type="button"
              variant="primary"
              disabled={!canMutate || !pinTarget}
              onClick={() => void handlePin()}
            >
              {busy ? t.pinning : t.pinHullBtn}
            </Button>
          </div>
        </section>
      )}

      {/* Healthy pinned save binding */}
      {state.status === "matched" && state.binding && state.activeHull && (
        <section className={s.card} data-testid="hull-pinned-card">
          <div className={s.cardHead}>
            <h3 className={s.cardTitle}>
              <Layers size={16} />
              {t.pinnedHullHeading}
            </h3>
            <span className={`${s.badge} ${s.badgeOk}`}>
              {state.binding.hullId} · v{state.binding.hullVersion}
            </span>
          </div>
          <div className={s.metaGrid}>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.hullLabel}</span>
              <span className={s.metaValue}>{hullDisplayName(state.activeHull, language)}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.idLabel}</span>
              <span className={s.metaValue}>{state.binding.hullId}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.versionLabel}</span>
              <span className={s.metaValue}>v{state.binding.hullVersion}</span>
            </div>
            <div className={s.metaBox}>
              <span className={s.metaLabel}>{t.pinnedByLabel}</span>
              <span className={s.metaValue}>{state.binding.pinnedBy}</span>
            </div>
          </div>
          <HullSpecsCard hull={state.activeHull} compact />
        </section>
      )}

      {/* Installed catalog */}
      <section className={s.card}>
        <div className={s.cardHead}>
          <h3 className={s.cardTitle}>{t.catalogHeading}</h3>
          <span className={s.badge}>{state.hulls.length}</span>
        </div>
        <p className={s.compactHint}>
          {state.requiresChoice ? t.multipleHullsHint : t.noExtraChoiceHint}
        </p>
        <div className={s.catalogGrid}>
          {state.hulls.map((hull) => {
            const isPinned = state.activeHull?.id === hull.id;
            const bow = bowNoteLabel(hull.bowNoteKey, t);
            return (
              <article
                key={hull.id}
                className={`${s.hullCard} ${isPinned ? s.hullCardSelected : ""}`}
                data-hull-card={hull.id}
              >
                <div className={s.cardHead}>
                  <strong className={s.cardTitle}>{hullDisplayName(hull, language)}</strong>
                  <span className={`${s.badge} ${isPinned ? s.badgeOk : s.badgeAccent}`}>
                    {hull.id} · v{hull.version}
                  </span>
                </div>
                {hullDisplaySummary(hull, language) && (
                  <p className={s.hullSummary}>{hullDisplaySummary(hull, language)}</p>
                )}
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
              </article>
            );
          })}
        </div>
      </section>

      {/* Invalid / skipped manifest diagnostics */}
      {state.invalidManifests.length > 0 && (
        <section className={`${s.card} ${s.cardWarn}`} data-testid="invalid-manifests-section">
          <div className={s.cardHead}>
            <h3 className={s.cardTitle}>{t.invalidHeading}</h3>
            <span className={`${s.badge} ${s.badgeWarn}`}>{state.invalidManifests.length}</span>
          </div>
          <ul className={s.list}>
            {state.invalidManifests.map((item) => (
              <li key={`${item.file}-${item.reasonCode}`} className={s.listItem}>
                <strong>{item.file}</strong>
                <span className={s.listMeta}>
                  {t.invalidReasons[item.reasonCode] ?? item.reasonCode}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}

      {/* Registry history */}
      <section className={s.card}>
        <div className={s.cardHead}>
          <h3 className={s.cardTitle}>{t.historyHeading}</h3>
          <span className={s.badge}>{state.history.length}</span>
        </div>
        {state.history.length === 0 ? (
          <p className={s.compactHint}>{t.emptyHistory}</p>
        ) : (
          <ul className={s.list}>
            {[...state.history].reverse().map((event) => (
              <li key={event.id} className={s.listItem}>
                <span>{formatEventSummary(event, t)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
