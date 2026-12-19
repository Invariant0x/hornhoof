import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import type { Feature } from "@contract";
import { Badge, Button, CutFrame, Field, Notice } from "#controls";
import { useCopy, useLocale, type Copy, type Language } from "#locale";
import {
  DEFAULT_ENDPOINT,
  deleteSchedule,
  getSchedules,
  scheduleTask,
  updateSchedule,
  type HoldReason,
  type RunOutcome,
  type SchedulePlan,
  type SchedulesSnapshot,
} from "./client";
import styles from "./schedules.module.css";

export {
  DEFAULT_ENDPOINT,
  deleteSchedule,
  getSchedules,
  parseJournalEntry,
  parsePlan,
  parseSnapshot,
  proposeScheduleIntent,
  scheduleTask,
  updateSchedule,
} from "./client";
export type {
  HoldReason,
  JournalEntry,
  PlanKind,
  RequestOptions,
  RunOutcome,
  ScheduleIntentParams,
  SchedulePlan,
  ScheduleTaskParams,
  ScheduleTaskResult,
  SchedulesSnapshot,
  StaffMember,
  UpdateScheduleParams,
} from "./client";

export type SchedulesProps = Partial<Feature> & {
  memberId?: string;
  paused?: boolean;
  onTalk?: (id: string) => void;
  initialData?: SchedulesSnapshot;
};

type ScheduleMode = "interval" | "daily";

type Dict = {
  title: string;
  loading: string;
  empty: string;
  pausedBanner: string;
  offlineWorker: string;
  talkAction: string;
  addTitle: string;
  employeeLabel: string;
  modeLabel: string;
  modeInterval: string;
  modeDaily: string;
  minutesLabel: string;
  timeLabel: string;
  timeZoneLabel: string;
  orderLabel: string;
  orderPlaceholder: string;
  addButton: string;
  saving: string;
  pausePlan: string;
  resumePlan: string;
  rebindPlan: string;
  clearHold: string;
  deletePlan: string;
  opsWatchLabel: string;
  opsWatchAuto: string;
  running: string;
  disabled: string;
  nextDue: string;
  lastRun: string;
  recentJournal: string;
  everyMinutes: (m: number) => string;
  dailyAt: (at: string, tz: string) => string;
  hold: Record<HoldReason, string>;
  outcome: Record<RunOutcome, string>;
  loadFailed: string;
  saveFailed: string;
};

const COPY: Copy<Dict> = {
  en: {
    title: "Schedules",
    loading: "Loading schedules…",
    empty: "No active timers for this employee yet.",
    pausedBanner: "Company work is paused. Timers will not run or catch up missed slots.",
    offlineWorker: "Worker dispatch is not connected yet.",
    talkAction: "Open chat",
    addTitle: "Add timer",
    employeeLabel: "Employee",
    modeLabel: "Schedule type",
    modeInterval: "Every N minutes",
    modeDaily: "Daily at local time",
    minutesLabel: "Interval (minutes, min 1)",
    timeLabel: "Local time (HH:MM)",
    timeZoneLabel: "IANA timezone",
    orderLabel: "Instruction",
    orderPlaceholder: "Describe what the employee should do on each run",
    addButton: "Schedule",
    saving: "Saving…",
    pausePlan: "Disable",
    resumePlan: "Enable",
    rebindPlan: "Bind to current profile",
    clearHold: "Confirm & resume",
    deletePlan: "Remove",
    opsWatchLabel: "Operations watch",
    opsWatchAuto: "Auto",
    running: "Running",
    disabled: "Off",
    nextDue: "Next",
    lastRun: "Last",
    recentJournal: "Recent runs",
    everyMinutes: (m) => (m === 1 ? "Every 1 minute" : `Every ${m} minutes`),
    dailyAt: (at, tz) => `Daily ${at} (${tz})`,
    hold: {
      profile_changed: "Profile changed — bound to original profile, automatic runs stopped.",
      ambiguous_failure: "Unknown completion — automatic paid retries stopped until confirmed.",
      skill_removed: "Stopped because ops-task-watch skill is no longer active.",
      agent_excluded: "Stopped: the employee has left the crew; the plan and its history are kept.",
    },
    outcome: {
      succeeded: "Succeeded",
      offline: "Offline",
      blocked_auth: "Sign-in required",
      blocked_limit: "Rate limit",
      busy: "Busy",
      profile_changed: "Profile changed",
      paused: "Paused",
      unknown_completion: "Unknown outcome",
      interrupted_restart: "Interrupted on restart",
      skipped_late: "Skipped (late)",
      skill_removed: "Skill removed",
      agent_excluded: "Left the crew",
    },
    loadFailed: "Could not load schedules.",
    saveFailed: "Could not update schedule.",
  },
  ru: {
    title: "Расписание",
    loading: "Загрузка расписаний…",
    empty: "Для этого сотрудника пока нет активных таймеров.",
    pausedBanner: "Работа компании на паузе. Таймеры остановлены и не догоняют пропуски.",
    offlineWorker: "Служба сотрудников пока не подключена.",
    talkAction: "Открыть чат",
    addTitle: "Новый таймер",
    employeeLabel: "Сотрудник",
    modeLabel: "Режим",
    modeInterval: "Каждые N минут",
    modeDaily: "Ежедневно по местному времени",
    minutesLabel: "Интервал (мин, от 1)",
    timeLabel: "Местное время (ЧЧ:ММ)",
    timeZoneLabel: "Часовой пояс IANA",
    orderLabel: "Поручение",
    orderPlaceholder: "Что сотрудник должен проверять или выполнять по расписанию",
    addButton: "Запланировать",
    saving: "Сохранение…",
    pausePlan: "Выключить",
    resumePlan: "Включить",
    rebindPlan: "Привязать к текущему профилю",
    clearHold: "Подтвердить и возобновить",
    deletePlan: "Удалить",
    opsWatchLabel: "Дежурный осмотр",
    opsWatchAuto: "Авто",
    running: "Выполняется",
    disabled: "Выкл",
    nextDue: "Следующий",
    lastRun: "Последний",
    recentJournal: "Последние запуски",
    everyMinutes: (m) => (m === 1 ? "Каждую 1 минуту" : `Каждые ${m} мин`),
    dailyAt: (at, tz) => `Ежедневно в ${at} (${tz})`,
    hold: {
      profile_changed: "Профиль изменился — таймер привязан к прежнему профилю и остановлен.",
      ambiguous_failure: "Неизвестный исход — автоповтор платного запуска заблокирован.",
      skill_removed: "Остановлено: навык ops-task-watch снят с сотрудника.",
      agent_excluded: "Остановлено: сотрудник исключён из команды; расписание и история сохранены.",
    },
    outcome: {
      succeeded: "Успешно",
      offline: "Нет связи",
      blocked_auth: "Нужен вход",
      blocked_limit: "Лимит",
      busy: "Занят",
      profile_changed: "Смена профиля",
      paused: "Пауза",
      unknown_completion: "Неизвестный исход",
      interrupted_restart: "Прерван перезапуском",
      skipped_late: "Пропущен",
      skill_removed: "Навык снят",
      agent_excluded: "Исключён из команды",
    },
    loadFailed: "Не удалось загрузить расписания.",
    saveFailed: "Не удалось сохранить расписание.",
  },
  "pt-BR": {
    title: "Agendamentos",
    loading: "Carregando agendamentos…",
    empty: "Nenhum temporizador ativo para este colaborador.",
    pausedBanner: "A empresa está em pausa. Os temporizadores não executam nem recuperam atrasos.",
    offlineWorker: "O despachante de colaboradores ainda não está conectado.",
    talkAction: "Abrir conversa",
    addTitle: "Novo temporizador",
    employeeLabel: "Colaborador",
    modeLabel: "Tipo",
    modeInterval: "A cada N minutos",
    modeDaily: "Diário no horário local",
    minutesLabel: "Intervalo (minutos, mín. 1)",
    timeLabel: "Horário local (HH:MM)",
    timeZoneLabel: "Fuso horário IANA",
    orderLabel: "Instrução",
    orderPlaceholder: "O que o colaborador deve executar a cada disparo",
    addButton: "Agendar",
    saving: "Salvando…",
    pausePlan: "Desativar",
    resumePlan: "Ativar",
    rebindPlan: "Vincular ao perfil atual",
    clearHold: "Confirmar e retomar",
    deletePlan: "Remover",
    opsWatchLabel: "Vigilância operacional",
    opsWatchAuto: "Auto",
    running: "Em execução",
    disabled: "Desligado",
    nextDue: "Próximo",
    lastRun: "Último",
    recentJournal: "Execuções recentes",
    everyMinutes: (m) => (m === 1 ? "A cada 1 minuto" : `A cada ${m} minutos`),
    dailyAt: (at, tz) => `Diário às ${at} (${tz})`,
    hold: {
      profile_changed: "Perfil alterado — vinculado ao perfil original, execuções pausadas.",
      ambiguous_failure: "Resultado desconhecido — repetição paga automática bloqueada.",
      skill_removed: "Interrompido porque a habilidade ops-task-watch foi removida.",
      agent_excluded: "Interrompido: o funcionário saiu da equipe; o agendamento e o histórico foram mantidos.",
    },
    outcome: {
      succeeded: "Concluído",
      offline: "Offline",
      blocked_auth: "Login necessário",
      blocked_limit: "Limite atingido",
      busy: "Ocupado",
      profile_changed: "Perfil alterado",
      paused: "Pausado",
      unknown_completion: "Resultado desconhecido",
      interrupted_restart: "Interrompido no reinício",
      skipped_late: "Ignorado (atrasado)",
      skill_removed: "Habilidade removida",
      agent_excluded: "Saiu da equipe",
    },
    loadFailed: "Não foi possível carregar os agendamentos.",
    saveFailed: "Não foi possível atualizar o agendamento.",
  },
};

function defaultTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

function formatTimestamp(ms: number, language: Language): string {
  try {
    return new Intl.DateTimeFormat(language, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(ms));
  } catch {
    return new Date(ms).toISOString();
  }
}

function makeRequestId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `req-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

/// One request id per distinct form: a repeat of the same form (a lost answer, a second click)
/// carries the id again and the server answers it with the plan it already made; a changed form
/// is a new request.
export function requestForForm(
  held: { key: string; id: string } | null,
  key: string,
  make: () => string = makeRequestId,
): { key: string; id: string } {
  return held?.key === key ? held : { key, id: make() };
}

function scheduleHeading(plan: SchedulePlan, t: Dict): string {
  if (plan.minutes !== undefined) return t.everyMinutes(plan.minutes);
  if (plan.at && plan.timeZone) return t.dailyAt(plan.at, plan.timeZone);
  return t.title;
}

export default function View({
  endpoint = DEFAULT_ENDPOINT,
  memberId,
  paused,
  onTalk,
  initialData,
}: SchedulesProps) {
  const t = useCopy(COPY);
  const { language } = useLocale();
  const baseId = useId();

  const [data, setData] = useState<SchedulesSnapshot | null>(initialData ?? null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [selectedAgent, setSelectedAgent] = useState(memberId ?? "");
  const [mode, setMode] = useState<ScheduleMode>("interval");
  const [minutes, setMinutes] = useState("15");
  const [dailyAt, setDailyAt] = useState("09:00");
  const [timeZone, setTimeZone] = useState(defaultTimeZone);
  const [order, setOrder] = useState("");
  const heldRequest = useRef<{ key: string; id: string } | null>(null);

  useEffect(() => {
    if (memberId) setSelectedAgent(memberId);
  }, [memberId]);

  const reload = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const snapshot = await getSchedules(signal, { endpoint, memberId });
        setData(snapshot);
        setError(null);
        if (!memberId && snapshot.staff.length > 0) {
          const firstId = snapshot.staff[0]?.id ?? "";
          if (firstId) setSelectedAgent((prev) => prev || firstId);
        }
      } catch (err) {
        if (signal?.aborted) return;
        setError(err instanceof Error ? err.message : t.loadFailed);
      }
    },
    [endpoint, memberId, t.loadFailed],
  );

  useEffect(() => {
    if (initialData) return;
    const controller = new AbortController();
    void reload(controller.signal);
    return () => controller.abort();
  }, [initialData, reload]);

  const effectivePaused = Boolean(paused ?? data?.paused);
  const canManage = Boolean(data?.canManage);
  const targetAgentId = memberId ?? selectedAgent;

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (!targetAgentId || !order.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      const parsedMinutes = Number.parseInt(minutes, 10);
      const when =
        mode === "interval"
          ? { minutes: Number.isFinite(parsedMinutes) ? parsedMinutes : 1 }
          : { at: dailyAt.trim(), timeZone: timeZone.trim() };
      const form = { agentId: targetAgentId, order: order.trim(), ...when };
      heldRequest.current = requestForForm(heldRequest.current, JSON.stringify(form));
      await scheduleTask({ ...form, requestId: heldRequest.current.id }, { endpoint });
      heldRequest.current = null;
      setOrder("");
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t.saveFailed);
    } finally {
      setBusy(false);
    }
  }

  async function onPatch(id: string, patch: Parameters<typeof updateSchedule>[1]) {
    setBusy(true);
    setError(null);
    try {
      const updated = await updateSchedule(id, patch, { endpoint });
      setData((prev) =>
        prev
          ? {
              ...prev,
              plans: prev.plans.map((plan) => (plan.id === updated.id ? updated : plan)),
            }
          : prev,
      );
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t.saveFailed);
    } finally {
      setBusy(false);
    }
  }

  async function onDelete(id: string) {
    setBusy(true);
    setError(null);
    try {
      await deleteSchedule(id, { endpoint });
      await reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t.saveFailed);
    } finally {
      setBusy(false);
    }
  }

  return (
    <CutFrame as="section" className={styles.panel} aria-labelledby={`${baseId}-title`}>
      <header className={styles.header}>
        <div className={styles.titleGroup}>
          <h3 id={`${baseId}-title`} className={styles.title}>
            {t.title}
          </h3>
          {data && <Badge>{data.plans.length}</Badge>}
        </div>
        {onTalk && targetAgentId && (
          <Button variant="ghost" onClick={() => onTalk(targetAgentId)}>
            {t.talkAction}
          </Button>
        )}
      </header>

      {effectivePaused && <Notice>{t.pausedBanner}</Notice>}
      {data && !data.workerConnected && <Notice>{t.offlineWorker}</Notice>}
      {error && <Notice error>{error}</Notice>}

      {!data ? (
        <p className={styles.empty}>{t.loading}</p>
      ) : data.plans.length === 0 ? (
        <p className={styles.empty}>{t.empty}</p>
      ) : (
        <ul className={styles.list}>
          {data.plans.map((plan) => {
            const profileMismatch = plan.holdReason === "profile_changed" || plan.profileChanged;
            const effectiveHold =
              plan.holdReason ?? (profileMismatch ? "profile_changed" : undefined);
            return (
              <li
                key={plan.id}
                className={`${styles.plan} ${effectiveHold ? styles.planHeld : ""}`}
              >
                <div className={styles.planTop}>
                  <div className={styles.badges}>
                    <span className={styles.scheduleLabel}>{scheduleHeading(plan, t)}</span>
                    {plan.kind === "ops_watch" && <Badge>{t.opsWatchLabel}</Badge>}
                    {plan.autoManaged && <Badge>{t.opsWatchAuto}</Badge>}
                    {plan.running && <Badge>{t.running}</Badge>}
                    {!plan.enabled && <Badge>{t.disabled}</Badge>}
                    {plan.lastOutcome && <Badge>{t.outcome[plan.lastOutcome]}</Badge>}
                  </div>
                  {canManage && (
                    <div className={styles.actions}>
                      {profileMismatch && (
                        <Button
                          variant="primary"
                          disabled={busy || !plan.workerConnected}
                          onClick={() => void onPatch(plan.id, { rebind: true })}
                        >
                          {t.rebindPlan}
                        </Button>
                      )}
                      {plan.holdReason === "ambiguous_failure" && (
                        <Button
                          variant="primary"
                          disabled={busy}
                          onClick={() => void onPatch(plan.id, { clearHold: true })}
                        >
                          {t.clearHold}
                        </Button>
                      )}
                      <Button
                        variant="secondary"
                        disabled={busy}
                        onClick={() => void onPatch(plan.id, { enabled: !plan.enabled })}
                      >
                        {plan.enabled ? t.pausePlan : t.resumePlan}
                      </Button>
                      <Button
                        variant="danger"
                        disabled={busy}
                        onClick={() => void onDelete(plan.id)}
                      >
                        {t.deletePlan}
                      </Button>
                    </div>
                  )}
                </div>

                {plan.order && <p className={styles.orderText}>{plan.order}</p>}
                {effectiveHold && <p className={styles.warning}>{t.hold[effectiveHold]}</p>}

                <div className={styles.meta}>
                  <span>
                    {t.nextDue}: {formatTimestamp(plan.nextDueAtMs, language)}
                  </span>
                  {plan.lastRunAtMs !== undefined && (
                    <span>
                      {t.lastRun}: {formatTimestamp(plan.lastRunAtMs, language)}
                    </span>
                  )}
                  {plan.lastSummary && <span>{plan.lastSummary}</span>}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {data && canManage && (
        <form className={styles.form} onSubmit={(e) => void onSubmit(e)}>
          <div className={styles.row}>
            {!memberId && data.staff.length > 0 && (
              <label className={styles.selectField} htmlFor={`${baseId}-agent`}>
                {t.employeeLabel}
                <select
                  id={`${baseId}-agent`}
                  className={styles.select}
                  value={selectedAgent}
                  disabled={busy}
                  onChange={(e) => setSelectedAgent(e.target.value)}
                >
                  {data.staff.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.name}
                    </option>
                  ))}
                </select>
              </label>
            )}

            <label className={styles.selectField} htmlFor={`${baseId}-mode`}>
              {t.modeLabel}
              <select
                id={`${baseId}-mode`}
                className={styles.select}
                value={mode}
                disabled={busy}
                onChange={(e) => setMode(e.target.value as ScheduleMode)}
              >
                <option value="interval">{t.modeInterval}</option>
                <option value="daily">{t.modeDaily}</option>
              </select>
            </label>

            {mode === "interval" ? (
              <Field
                label={t.minutesLabel}
                type="number"
                min={1}
                max={43200}
                value={minutes}
                disabled={busy}
                onChange={(e) => setMinutes(e.target.value)}
              />
            ) : (
              <>
                <Field
                  label={t.timeLabel}
                  type="time"
                  value={dailyAt}
                  disabled={busy}
                  onChange={(e) => setDailyAt(e.target.value)}
                />
                <Field
                  label={t.timeZoneLabel}
                  type="text"
                  value={timeZone}
                  disabled={busy}
                  onChange={(e) => setTimeZone(e.target.value)}
                />
              </>
            )}
          </div>

          <label className={styles.selectField} htmlFor={`${baseId}-order`}>
            {t.orderLabel}
            <textarea
              id={`${baseId}-order`}
              className={styles.textarea}
              maxLength={2000}
              value={order}
              disabled={busy}
              placeholder={t.orderPlaceholder}
              onChange={(e) => setOrder(e.target.value)}
            />
          </label>

          <div className={styles.actions}>
            <Button
              type="submit"
              variant="primary"
              disabled={busy || !targetAgentId || !order.trim() || !data.workerConnected}
            >
              {busy ? t.saving : t.addButton}
            </Button>
          </div>
        </form>
      )}

      {data && data.journal.length > 0 && (
        <div className={styles.journal}>
          <h4 className={styles.journalTitle}>{t.recentJournal}</h4>
          <ul className={styles.list}>
            {data.journal.slice(0, 6).map((entry) => (
              <li key={entry.id} className={styles.journalItem}>
                <span>
                  {t.outcome[entry.outcome]}
                  {entry.summary ? ` — ${entry.summary}` : ""}
                </span>
                <span>{formatTimestamp(entry.finishedAtMs, language)}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </CutFrame>
  );
}
