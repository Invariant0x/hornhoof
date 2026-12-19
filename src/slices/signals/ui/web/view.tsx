import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  RadioTower,
  RefreshCw,
  Send,
  ShieldAlert,
  ShieldCheck,
  VolumeX,
} from "lucide-react";
import { Badge, Button, CutFrame, Field, Notice, Select } from "#controls";
import { useCopy } from "#locale";
import type { Directory, Feature } from "@contract";
import {
  dismissSignal,
  fetchSignalsState,
  ingestSignal,
  proposeSignalReply,
  setDutyOfficer,
  setRadioSilence,
  transmitSignalReply,
  type SignalChannel,
  type SignalRecord,
  type SignalSeverity,
  type SignalsState,
} from "./client";
import { signalsCopy } from "./labels";
import s from "./signals.module.css";

type Tab = "signals" | "channels" | "log";

export type SignalsViewProps = Partial<Feature> & {
  directory?: Directory;
  initialOfficerId?: string;
  initialState?: SignalsState;
  paused?: boolean;
  owner?: boolean;
};

export default function SignalsView({
  directory,
  initialOfficerId,
  initialState,
  paused = false,
  owner = true,
}: SignalsViewProps) {
  const t = useCopy(signalsCopy);

  const [state, setState] = useState<SignalsState | null>(initialState ?? null);
  const [loading, setLoading] = useState(!initialState);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [tab, setTab] = useState<Tab>("signals");
  const rightPaneRef = useRef<HTMLDivElement>(null);

  const [selectedSignalId, setSelectedSignalId] = useState<string | null>(
    initialState?.signals[0]?.id ?? null,
  );
  const [watchDraft, setWatchDraft] = useState<string>(
    initialState?.dutyOfficerId ?? initialOfficerId ?? "",
  );
  const [silenceReason, setSilenceReason] = useState<string>(
    initialState?.radioSilenceReason ?? "",
  );
  const [replyText, setReplyText] = useState<string>(
    initialState?.signals[0]?.proposedReply?.text ?? "",
  );

  // Manual in-world signal log draft
  const [ingestChannel, setIngestChannel] = useState<SignalChannel>("local-beacon");
  const [ingestCallsign, setIngestCallsign] = useState("");
  const [ingestSubject, setIngestSubject] = useState("");
  const [ingestBody, setIngestBody] = useState("");
  const [ingestSeverity, setIngestSeverity] = useState<SignalSeverity>("routine");

  useEffect(() => {
    rightPaneRef.current?.scrollTo?.({ top: 0 });
  }, [tab]);

  const officers = useMemo(() => {
    if (state?.hiredOfficers) {
      return state.hiredOfficers.map((o) => ({ id: o.id, name: o.name, role: o.role }));
    }
    const members = directory?.members ?? [];
    return members
      .filter((m) => m.kind === "agent")
      .map((m) => ({ id: m.id, name: m.name, role: m.role }));
  }, [state, directory]);

  const syncFromState = useCallback((next: SignalsState, syncDrafts = true) => {
    setState((prev) => {
      if (syncDrafts) {
        setWatchDraft(next.dutyOfficerId ?? "");
        setSilenceReason(next.radioSilenceReason ?? "");
      } else if (prev) {
        setWatchDraft((cur) => (cur === (prev.dutyOfficerId ?? "") ? (next.dutyOfficerId ?? "") : cur));
        setSilenceReason((cur) => (cur === prev.radioSilenceReason ? next.radioSilenceReason : cur));
      }
      return next;
    });
    setSelectedSignalId((prev) => {
      if (prev && next.signals.some((sig) => sig.id === prev)) return prev;
      return next.signals[0]?.id ?? null;
    });
  }, []);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      setLoading(true);
      setError(null);
      try {
        const next = await fetchSignalsState(signal);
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

  useEffect(() => {
    if (initialState || paused) return;
    let activeController: AbortController | null = null;
    const timer = window.setInterval(() => {
      activeController?.abort();
      const controller = new AbortController();
      activeController = controller;
      void fetchSignalsState(controller.signal)
        .then((next) => syncFromState(next, false))
        .catch(() => {
          // Silent background poll; explicit refresh or mutation surfaces errors.
        });
    }, 2000);
    return () => {
      window.clearInterval(timer);
      activeController?.abort();
    };
  }, [initialState, paused, syncFromState]);

  const selectedSignal: SignalRecord | null = useMemo(() => {
    if (!state) return null;
    return state.signals.find((sig) => sig.id === selectedSignalId) ?? null;
  }, [state, selectedSignalId]);

  useEffect(() => {
    setReplyText(selectedSignal?.proposedReply?.text ?? "");
  }, [selectedSignal?.id, selectedSignal?.proposedReply?.text]);

  const canWrite = owner && !paused;
  const activeOfficerReady = state?.dutyOfficerStatus === "active";

  const officerOptions = useMemo(() => {
    const base = [{ value: "", label: t.unassignedWatch }];
    for (const o of officers) {
      base.push({ value: o.id, label: `${o.name} · ${o.role}` });
    }
    if (watchDraft && !officers.some((o) => o.id === watchDraft)) {
      base.push({ value: watchDraft, label: t.departedOfficer(watchDraft) });
    }
    return base;
  }, [officers, watchDraft, t]);

  const availableChannelOptions = useMemo(() => {
    const list = state?.channels ?? [];
    return list
      .filter((c) => c.available)
      .map((c) => ({ value: c.id, label: t.channelName(c.id) }));
  }, [state, t]);

  const severityOptions = useMemo(
    () => [
      { value: "routine", label: t.severityLabel("routine") },
      { value: "advisory", label: t.severityLabel("advisory") },
      { value: "priority", label: t.severityLabel("priority") },
    ],
    [t],
  );

  const handleSaveWatch = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await setDutyOfficer(watchDraft || null, state.revision);
      syncFromState(next);
      setNotice(t.watchSaved);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleSilence = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const enabling = !state.radioSilence;
      const next = await setRadioSilence(enabling, silenceReason, state.revision);
      syncFromState(next);
      setNotice(enabling ? t.silenceEnabledNotice : t.silenceLiftedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePropose = async (sig: SignalRecord) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await proposeSignalReply(sig.id, replyText, state.revision);
      syncFromState(res.state);
      setSelectedSignalId(res.signal.id);
      setNotice(t.draftSavedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTransmit = async (sig: SignalRecord) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await transmitSignalReply(sig.id, replyText, state.revision);
      syncFromState(res.state);
      setSelectedSignalId(res.signal.id);
      setNotice(t.transmittedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDismiss = async (sig: SignalRecord) => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const next = await dismissSignal(sig.id, state.revision);
      syncFromState(next);
      setNotice(t.dismissedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleIngest = async () => {
    if (!state || !canWrite) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await ingestSignal(
        {
          channel: ingestChannel,
          callsign: ingestCallsign.trim(),
          subject: ingestSubject.trim(),
          body: ingestBody.trim(),
          severity: ingestSeverity,
        },
        state.revision,
      );
      syncFromState(res.state);
      setSelectedSignalId(res.signal.id);
      setIngestCallsign("");
      setIngestSubject("");
      setIngestBody("");
      setTab("signals");
      setNotice(t.ingestedNotice);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const availableCount = state?.channels.filter((c) => c.available).length ?? 0;
  const effectiveWatchActivity = paused
    ? "paused"
    : (state?.watchActivity ?? "idle-no-officer");
  const isSelectedLocked =
    selectedSignal?.status === "transmitted" ||
    selectedSignal?.status === "dismissed" ||
    Boolean(selectedSignal?.transmission);

  return (
    <div className={s.shell}>
      <header className={s.header}>
        <div className={s.headerText}>
          <h2>{t.title}</h2>
          <p>{t.subtitle}</p>
        </div>
        <div className={s.headerActions}>
          <Badge>
            <Activity size={12} aria-hidden /> {t.watchActivityLabel(effectiveWatchActivity)}
          </Badge>
          <Badge>
            <ShieldCheck size={12} aria-hidden /> {t.safetyBadge}
          </Badge>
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
      {state?.radioSilence && (
        <Notice error>
          <VolumeX size={15} aria-hidden /> {t.radioSilenceActiveBanner}
        </Notice>
      )}
      {officers.length === 0 && <Notice>{t.noOfficersNotice}</Notice>}
      {state?.dutyOfficerStatus === "departed" && state.dutyOfficerId && (
        <Notice error>{t.departedOfficerNotice(state.dutyOfficerId)}</Notice>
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
          <div className={s.topGrid}>
            <CutFrame as="section" className={s.card}>
              <div className={s.cardHead}>
                <h3 className={s.cardTitle}>
                  <RadioTower size={15} aria-hidden /> {t.watchCardTitle}
                </h3>
                <Badge>
                  {state?.antennaBuilt ? t.watchParallelAntenna : t.watchSharedBridge}
                </Badge>
              </div>
              <p className={s.hint}>
                {state?.antennaBuilt ? t.antennaOnlineHint : t.antennaOfflineHint}
              </p>
              {state && (
                <p className={s.metaRow}>
                  <span>{t.watchTelemetry(state.activeWatchMs, state.watchCycle)}</span>
                </p>
              )}
              <label className={s.fieldBox}>
                <span>{t.dutyOfficerLabel}</span>
                <Select
                  aria-label={t.dutyOfficerLabel}
                  value={watchDraft}
                  onChange={setWatchDraft}
                  options={officerOptions}
                  disabled={!canWrite || busy}
                />
              </label>
              {canWrite && (
                <div className={s.actionsRow}>
                  <Button
                    variant="secondary"
                    onClick={() => void handleSaveWatch()}
                    disabled={busy || watchDraft === (state?.dutyOfficerId ?? "")}
                  >
                    {t.saveWatch}
                  </Button>
                </div>
              )}
            </CutFrame>

            <CutFrame
              as="section"
              className={s.card}
              data-silence={state?.radioSilence ? "true" : "false"}
            >
              <div className={s.cardHead}>
                <h3 className={s.cardTitle}>
                  <ShieldAlert size={15} aria-hidden /> {t.radioSilenceTitle}
                </h3>
                <div className={s.statsGrid}>
                  <div className={s.statTile}>
                    <span className={s.statLabel}>{t.statChannels}</span>
                    <span className={s.statValue}>
                      {availableCount}/{state?.channels.length ?? 4}
                    </span>
                  </div>
                  <div className={s.statTile}>
                    <span className={s.statLabel}>{t.statTransmitted}</span>
                    <span className={s.statValue}>{state?.transmittedCount ?? 0}</span>
                  </div>
                  <div className={s.statTile}>
                    <span className={s.statLabel}>{t.statBlocked}</span>
                    <span className={s.statValue}>{state?.blockedOutgoingCount ?? 0}</span>
                  </div>
                </div>
              </div>
              <Field
                label={t.radioSilenceTitle}
                type="text"
                value={silenceReason}
                onChange={(e) => setSilenceReason(e.target.value)}
                placeholder={t.radioSilenceReasonPlaceholder}
                disabled={!canWrite || busy}
              />
              {canWrite && (
                <div className={s.actionsRow}>
                  <Button
                    variant={state?.radioSilence ? "primary" : "danger"}
                    onClick={() => void handleToggleSilence()}
                    disabled={busy}
                  >
                    <VolumeX size={15} aria-hidden />
                    {state?.radioSilence ? t.liftSilence : t.enableSilence}
                  </Button>
                </div>
              )}
            </CutFrame>
          </div>

          <div className={s.tabs} role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={tab === "signals"}
              data-active={tab === "signals"}
              className={s.tab}
              onClick={() => setTab("signals")}
            >
              {t.tabSignals(state?.signals.length ?? 0)}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={tab === "channels"}
              data-active={tab === "channels"}
              className={s.tab}
              onClick={() => setTab("channels")}
            >
              {t.tabChannels(state?.channels.length ?? 0)}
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
              {tab === "signals" &&
                (state && state.signals.length > 0 ? (
                  state.signals.map((sig) => (
                    <CutFrame
                      key={sig.id}
                      as="article"
                      className={s.card}
                      data-selected={sig.id === selectedSignalId}
                    >
                      <div className={s.cardHead}>
                        <h3 className={s.cardTitle}>{sig.subject}</h3>
                        <div className={s.badges}>
                          {sig.autonomous && <Badge>{t.autonomousBadge}</Badge>}
                          <Badge>{t.statusLabel(sig.status)}</Badge>
                          <Badge>{t.severityLabel(sig.severity)}</Badge>
                        </div>
                      </div>
                      <div className={s.metaRow}>
                        <span>{sig.callsign}</span>
                        <span>{t.channelName(sig.channel)}</span>
                      </div>
                      <p className={s.bodyText}>{sig.body}</p>
                      <div className={s.actionsRow}>
                        <Button
                          variant="secondary"
                          onClick={() => setSelectedSignalId(sig.id)}
                          disabled={busy}
                        >
                          {t.inspectSignal}
                        </Button>
                        {canWrite && sig.status !== "dismissed" && sig.status !== "transmitted" && (
                          <Button
                            variant="ghost"
                            onClick={() => void handleDismiss(sig)}
                            disabled={busy}
                          >
                            {t.dismissButton}
                          </Button>
                        )}
                      </div>
                    </CutFrame>
                  ))
                ) : (
                  <div className={s.empty}>{t.emptySignals}</div>
                ))}

              {tab === "channels" &&
                (state?.channels ?? []).map((ch) => (
                  <CutFrame key={ch.id} as="article" className={s.card}>
                    <div className={s.cardHead}>
                      <h3 className={s.cardTitle}>{t.channelName(ch.id)}</h3>
                      <div className={s.badges}>
                        <Badge>
                          {ch.available ? t.channelAvailable : t.channelRequiresAntenna}
                        </Badge>
                        {ch.parallelWithBridge && <Badge>{t.channelParallelBadge}</Badge>}
                      </div>
                    </div>
                  </CutFrame>
                ))}

              {tab === "log" &&
                (state && state.eventLog.length > 0 ? (
                  state.eventLog.map((entry) => (
                    <div key={entry.id} className={s.logRow}>
                      <div className={s.badges}>
                        <Badge>{entry.kind}</Badge>
                      </div>
                      <span>{entry.summary}</span>
                    </div>
                  ))
                ) : (
                  <div className={s.empty}>{t.emptyLog}</div>
                ))}
            </div>

            <div className={s.pane} ref={rightPaneRef}>
              {tab === "channels" && canWrite ? (
                <CutFrame as="section" className={s.card}>
                  <h3 className={s.cardTitle}>{t.ingestTitle}</h3>
                  <div className={s.formGrid}>
                    <label className={s.fieldBox}>
                      <span>{t.fieldChannel}</span>
                      <Select
                        aria-label={t.fieldChannel}
                        value={ingestChannel}
                        onChange={(v) => setIngestChannel(v as SignalChannel)}
                        options={availableChannelOptions}
                        disabled={busy}
                      />
                    </label>
                    <label className={s.fieldBox}>
                      <span>{t.severityLabel(ingestSeverity)}</span>
                      <Select
                        aria-label={t.severityLabel(ingestSeverity)}
                        value={ingestSeverity}
                        onChange={(v) => setIngestSeverity(v as SignalSeverity)}
                        options={severityOptions}
                        disabled={busy}
                      />
                    </label>
                    <Field
                      label={t.fieldCallsign}
                      type="text"
                      value={ingestCallsign}
                      onChange={(e) => setIngestCallsign(e.target.value)}
                      placeholder="RELAY-07"
                      disabled={busy}
                    />
                    <Field
                      label={t.fieldSubject}
                      type="text"
                      value={ingestSubject}
                      onChange={(e) => setIngestSubject(e.target.value)}
                      disabled={busy}
                    />
                    <label className={`${s.fieldBox} ${s.fullSpan}`}>
                      <span>{t.fieldBody}</span>
                      <textarea
                        className={s.textarea}
                        value={ingestBody}
                        onChange={(e) => setIngestBody(e.target.value)}
                        disabled={busy}
                      />
                    </label>
                  </div>
                  <div className={s.actionsRow}>
                    <Button
                      variant="primary"
                      onClick={() => void handleIngest()}
                      disabled={
                        busy ||
                        !ingestCallsign.trim() ||
                        !ingestSubject.trim() ||
                        !ingestBody.trim()
                      }
                    >
                      {t.ingestButton}
                    </Button>
                  </div>
                </CutFrame>
              ) : selectedSignal ? (
                <CutFrame as="section" className={s.card} aria-label={selectedSignal.subject}>
                  <div className={s.cardHead}>
                    <h3 className={s.cardTitle}>{selectedSignal.subject}</h3>
                    <div className={s.badges}>
                      <Badge>{selectedSignal.callsign}</Badge>
                      <Badge>{t.statusLabel(selectedSignal.status)}</Badge>
                    </div>
                  </div>
                  <div className={s.metaRow}>
                    <span>{t.channelName(selectedSignal.channel)}</span>
                    <span>{t.severityLabel(selectedSignal.severity)}</span>
                  </div>
                  <p className={s.bodyText}>{selectedSignal.body}</p>

                  {selectedSignal.proposedReply && (
                    <div className={s.draftBox}>
                      <div className={s.badges}>
                        <Badge>{t.proposedBy(selectedSignal.proposedReply.authorName)}</Badge>
                        {selectedSignal.proposedReply.inboxLetterId ? (
                          <Badge>
                            {t.inboxDeliveredBadge(selectedSignal.proposedReply.inboxLetterId)}
                          </Badge>
                        ) : (
                          <Badge>{t.localWatchDraftBadge}</Badge>
                        )}
                        {selectedSignal.proposedReply.deduplicated && (
                          <Badge>{t.deduplicatedBadge}</Badge>
                        )}
                      </div>
                      <p className={s.hint}>{selectedSignal.proposedReply.rationale}</p>
                    </div>
                  )}

                  {selectedSignal.transmission && (
                    <div className={s.txBox}>
                      <p className={s.bodyText}>
                        {t.transmittedBanner(
                          selectedSignal.transmission.id,
                          selectedSignal.transmission.approvedBy,
                        )}
                      </p>
                      <p className={s.bodyText}>{selectedSignal.transmission.text}</p>
                    </div>
                  )}

                  {!isSelectedLocked && (
                    <label className={s.fieldBox}>
                      <span>{t.draftReplyLabel}</span>
                      <textarea
                        className={s.textarea}
                        value={replyText}
                        onChange={(e) => setReplyText(e.target.value)}
                        placeholder={t.draftReplyPlaceholder}
                        disabled={!canWrite || busy}
                      />
                    </label>
                  )}

                  {selectedSignal.status === "transmitted" && (
                    <p className={s.hint}>{t.transmittedLockedHint}</p>
                  )}
                  {!isSelectedLocked && !activeOfficerReady && (
                    <p className={s.hint}>{t.officerRequiredHint}</p>
                  )}
                  {!isSelectedLocked && state?.radioSilence && (
                    <p className={s.hint}>{t.silenceBlocksTransmitHint}</p>
                  )}

                  {canWrite && !isSelectedLocked && (
                    <div className={s.actionsRow}>
                      <Button
                        variant="secondary"
                        onClick={() => void handlePropose(selectedSignal)}
                        disabled={busy || !activeOfficerReady}
                      >
                        {t.proposeReply}
                      </Button>
                      <Button
                        variant="primary"
                        onClick={() => void handleTransmit(selectedSignal)}
                        disabled={
                          busy ||
                          Boolean(state?.radioSilence) ||
                          (!selectedSignal.proposedReply && !replyText.trim())
                        }
                      >
                        <Send size={14} aria-hidden />
                        {t.approveTransmit}
                      </Button>
                    </div>
                  )}
                </CutFrame>
              ) : (
                <div className={s.empty}>{t.selectSignalHint}</div>
              )}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
