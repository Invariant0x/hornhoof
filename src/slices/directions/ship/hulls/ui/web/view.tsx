import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertTriangle, CheckCircle2, RefreshCw, ShieldAlert } from "lucide-react";
import type { Feature } from "@contract";
import { Button, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import {
  extractErrorCode,
  fetchHullState,
  recoverHull,
  type HullStateResponse,
} from "./client";
import {
  errorMessage,
  hullDisplayName,
  labels,
} from "./labels";
import { notifyHullsUpdated } from "./onboarding";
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

  const recoverTarget = useMemo(
    () => state?.hulls.find((h) => h.id === recoverTargetId) ?? state?.hulls[0],
    [state, recoverTargetId],
  );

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
    </div>
  );
}
