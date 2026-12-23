import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import type { Feature } from "@contract";
import { Badge, Button, CutFrame, Field, Notice, Select, useInitialLoad, Loading } from "#controls";
import { useCopy, useLocale, type Copy, type Language } from "#locale";
import {
  DEFAULT_ENDPOINT,
  deleteSchedule,
  getSchedules,
  scheduleTask,
  updateSchedule,
  type HoldReason,
  type LetterState,
  type SchedulePlan,
  type SchedulesSnapshot,
} from "./client";
import { browserZone } from "./action";
import styles from "./schedules.module.css";

export {
  DEFAULT_ENDPOINT,
  deleteSchedule,
  getSchedules,
  parsePlan,
  parseSnapshot,
  proposeScheduleIntent,
  scheduleTask,
  updateSchedule,
} from "./client";
export type {
  HoldReason,
  RequestOptions,
  LetterState,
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
  addButton: string;
  saving: string;
  pausePlan: string;
  resumePlan: string;
  rebindPlan: string;
  deletePlan: string;
  disabled: string;
  nextDue: string;
  lastRun: string;
  everyMinutes: (m: number) => string;
  dailyAt: (at: string, tz: string) => string;
  hold: Record<HoldReason, string>;
  letter: Record<LetterState, string>;
  loadFailed: string;
  saveFailed: string;
};

const COPY: Copy<Dict> = {
  en: {
    title: "Schedules",
    loading: "Loading schedules…",
    empty: "No timers.",
    pausedBanner: "Company work is paused: timers stop and missed runs are not made up.",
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
    addButton: "Schedule",
    saving: "Saving…",
    pausePlan: "Disable",
    resumePlan: "Enable",
    rebindPlan: "Bind to current profile",
    deletePlan: "Remove",
    disabled: "Off",
    nextDue: "Next",
    lastRun: "Last",
    everyMinutes: (m) => (m === 1 ? "Every 1 minute" : `Every ${m} minutes`),
    dailyAt: (at, tz) => `Daily ${at} (${tz})`,
    hold: {
      profile_changed: "The profile changed; the timer is stopped.",
      agent_excluded: "Stopped: the agent was removed from the team.",
      unrecognized: "Stopped for a reason this page does not recognise. Reload the page.",
    },
    letter: {
      pending: "Letter waits in the mailbox",
      completed: "Done",
      absent: "Handled",
      not_sent: "Not sent",
    },
    loadFailed: "Could not load schedules.",
    saveFailed: "Could not update schedule.",
  },
  ru: {
    title: "Расписание",
    loading: "Загрузка расписаний…",
    empty: "Таймеров нет.",
    pausedBanner: "Работа компании на паузе: таймеры стоят, пропуски не догоняются.",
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
    addButton: "Запланировать",
    saving: "Сохранение…",
    pausePlan: "Выключить",
    resumePlan: "Включить",
    rebindPlan: "Привязать к текущему профилю",
    deletePlan: "Удалить",
    disabled: "Выкл",
    nextDue: "Следующий",
    lastRun: "Последний",
    everyMinutes: (m) => (m === 1 ? "Каждую 1 минуту" : `Каждые ${m} мин`),
    dailyAt: (at, tz) => `Ежедневно в ${at} (${tz})`,
    hold: {
      profile_changed: "Профиль изменился, таймер остановлен.",
      agent_excluded: "Остановлено: сотрудник исключён из команды.",
      unrecognized: "Остановлено по неизвестной причине. Обновите страницу.",
    },
    letter: {
      pending: "Письмо ждёт в ящике",
      completed: "Выполнено",
      absent: "Обработано",
      not_sent: "Не отправлено",
    },
    loadFailed: "Не удалось загрузить расписания.",
    saveFailed: "Не удалось сохранить расписание.",
  },
  "pt-BR": {
    title: "Agendamentos",
    loading: "Carregando agendamentos…",
    empty: "Sem timers.",
    pausedBanner: "Trabalho em pausa: os timers param e as execuções perdidas não são recuperadas.",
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
    addButton: "Agendar",
    saving: "Salvando…",
    pausePlan: "Desativar",
    resumePlan: "Ativar",
    rebindPlan: "Vincular ao perfil atual",
    deletePlan: "Remover",
    disabled: "Desligado",
    nextDue: "Próximo",
    lastRun: "Último",
    everyMinutes: (m) => (m === 1 ? "A cada 1 minuto" : `A cada ${m} minutos`),
    dailyAt: (at, tz) => `Diário às ${at} (${tz})`,
    hold: {
      profile_changed: "O perfil mudou; o timer foi parado.",
      agent_excluded: "Parado: o agente saiu da equipe.",
      unrecognized: "Parado por um motivo que esta página não reconhece. Recarregue a página.",
    },
    letter: {
      pending: "A carta aguarda na caixa",
      completed: "Concluído",
      absent: "Tratada",
      not_sent: "Não enviada",
    },
    loadFailed: "Não foi possível carregar os agendamentos.",
    saveFailed: "Não foi possível atualizar o agendamento.",
  },
};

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

/** A schedule runs on the server: an open one is read again so that what it did shows by itself. */
export function keepFresh(reload: () => void): () => void {
  const timer = setInterval(reload, 30_000);
  return () => clearInterval(timer);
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
  const [timeZone, setTimeZone] = useState(browserZone);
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

  useInitialLoad(Boolean(initialData), reload);
  useEffect(() => keepFresh(() => void reload()), [reload]);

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
        <Loading text={t.loading} />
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
                    {!plan.enabled && <Badge>{t.disabled}</Badge>}
                    {plan.lastLetter && <Badge>{t.letter[plan.lastLetter]}</Badge>}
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
                <Select
                  id={`${baseId}-agent`}
                  aria-label={t.employeeLabel}
                  value={selectedAgent}
                  disabled={busy}
                  onChange={setSelectedAgent}
                  options={data.staff.map((w) => ({ value: w.id, label: w.name }))}
                />
              </label>
            )}

            <label className={styles.selectField} htmlFor={`${baseId}-mode`}>
              {t.modeLabel}
              <Select
                id={`${baseId}-mode`}
                aria-label={t.modeLabel}
                value={mode}
                disabled={busy}
                onChange={(next) => setMode(next as ScheduleMode)}
                options={[{ value: "interval", label: t.modeInterval }, { value: "daily", label: t.modeDaily }]}
              />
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

          <Field
            multiline
            label={t.orderLabel}
            rows={2}
            maxLength={2000}
            value={order}
            disabled={busy}
            onChange={(e) => setOrder(e.target.value)}
          />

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

    </CutFrame>
  );
}
