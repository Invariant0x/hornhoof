import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import type { Feature } from "@contract";
import { Badge, Button, CutFrame, Field, Notice, Select, Loading } from "#controls";
import { useCopy, useLocale, type Copy, type Language } from "#locale";
import { keepSame, left, pollVisible, randomId } from "#api";
import {
  deleteOwn,
  deleteSchedule,
  getSchedules,
  scheduleTask,
  updateSchedule,
  type HoldReason,
  type LetterState,
  type OwnTimer,
  type SchedulePlan,
  type SchedulesSnapshot,
  browserZone,
} from "./client";
import { OwnPlan, type OwnWords } from "./own";
import styles from "./schedules.module.css";

export type SchedulesProps = Partial<Feature> & {
  memberId?: string;
  paused?: boolean;
  initialData?: SchedulesSnapshot;
  /** The agent's own timers, from the one answer the team read. */
  own?: OwnTimer[];
  /** Its core did not answer, so its own timers are not known. */
  unread?: boolean;
  /** A schedule or a timer changed: the team reads its answer again. */
  onChanged?: () => void;
};

type ScheduleMode = "interval" | "daily";

type Dict = OwnWords & {
  unreadOwn: string;
  title: string;
  loading: string;
  empty: string;
  pausedBanner: string;
  offlineWorker: string;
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
  disabled: string;
  lastRun: string;
  onceIn: (m: number) => string;
  /** `unrecognized`: a reason of a server newer than this page. */
  hold: Record<HoldReason | "unrecognized", string>;
  letter: Record<LetterState, string>;
  loadFailed: string;
  saveFailed: string;
};

const COPY: Copy<Dict> = {
  en: {
    title: "Schedules",
    loading: "Loading schedules…",
    empty: "No timers.",
    pausedBanner: "Work on the ship is paused: timers stop and missed runs are not made up.",
    offlineWorker: "Worker dispatch is not connected yet.",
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
    onceIn: (m) => `Once, in ${m} min`,
    onceAt: (at, tz) => `Once at ${at} (${tz})`,
    hold: {
      profile_changed: "The profile changed; the timer is stopped.",
      agent_excluded: "Stopped: the agent was removed from the team.",
      unrecognized: "Stopped for a reason this page does not recognise. Reload the page.",
    },
    letter: {
      pending: "Letter waits in the mailbox",
      completed: "Done",
      not_sent: "Not sent",
    },
    ownBadge: "Set by the agent",
    onEvent: "When an event comes",
    onceOwn: "Once",
    everySeconds: (s) => `Every ${s} s`,
    unreadOwn: "The agent's own timers cannot be read now.",
    loadFailed: "Could not load schedules.",
    saveFailed: "Could not update schedule.",
  },
  ru: {
    title: "Расписание",
    loading: "Загрузка расписаний…",
    empty: "Таймеров нет.",
    pausedBanner: "Работа на корабле на паузе: таймеры стоят, пропуски не догоняются.",
    offlineWorker: "Служба сотрудников пока не подключена.",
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
    onceIn: (m) => `Один раз, через ${m} мин`,
    onceAt: (at, tz) => `Один раз в ${at} (${tz})`,
    hold: {
      profile_changed: "Профиль изменился, таймер остановлен.",
      agent_excluded: "Остановлено: сотрудник исключён из команды.",
      unrecognized: "Остановлено по неизвестной причине. Обновите страницу.",
    },
    letter: {
      pending: "Письмо ждёт в ящике",
      completed: "Выполнено",
      not_sent: "Не отправлено",
    },
    ownBadge: "Поставил агент",
    onEvent: "Когда придёт событие",
    onceOwn: "Один раз",
    everySeconds: (s) => `Каждые ${s} с`,
    unreadOwn: "Таймеры самого агента сейчас не прочитать.",
    loadFailed: "Не удалось загрузить расписания.",
    saveFailed: "Не удалось сохранить расписание.",
  },
  "pt-BR": {
    title: "Agendamentos",
    loading: "Carregando agendamentos…",
    empty: "Sem timers.",
    pausedBanner: "Trabalho em pausa: os timers param e as execuções perdidas não são recuperadas.",
    offlineWorker: "O serviço de colaboradores ainda não está conectado.",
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
    onceIn: (m) => `Uma vez, em ${m} min`,
    onceAt: (at, tz) => `Uma vez às ${at} (${tz})`,
    hold: {
      profile_changed: "O perfil mudou; o timer foi parado.",
      agent_excluded: "Parado: o agente foi removido da equipe.",
      unrecognized: "Parado por um motivo que esta página não reconhece. Recarregue a página.",
    },
    letter: {
      pending: "A carta aguarda na caixa",
      completed: "Concluída",
      not_sent: "Não enviada",
    },
    ownBadge: "Criado pelo agente",
    onEvent: "Quando chegar um evento",
    onceOwn: "Uma vez",
    everySeconds: (s) => `A cada ${s} s`,
    unreadOwn: "Não é possível ler agora os timers do próprio agente.",
    loadFailed: "Não foi possível carregar os agendamentos.",
    saveFailed: "Não foi possível atualizar o agendamento.",
  },
};

function formatTimestamp(ms: number, language: Language): string {
  return new Intl.DateTimeFormat(language, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ms));
}

/// One request id per distinct form: a repeat of the same form (a lost answer, a second click)
/// carries the id again and the server answers it with the plan it already made; a changed form
/// is a new request.
export function requestForForm(
  held: { key: string; id: string } | null,
  key: string,
  make: () => string = randomId,
): { key: string; id: string } {
  return held?.key === key ? held : { key, id: make() };
}

function scheduleHeading(plan: SchedulePlan, t: Dict): string {
  if (plan.minutes !== undefined) return (plan.once ? t.onceIn : t.everyMinutes)(plan.minutes);
  if (plan.at && plan.timeZone) return (plan.once ? t.onceAt : t.dailyAt)(plan.at, plan.timeZone);
  return t.title;
}

export default function View({
  memberId = "",
  paused,
  initialData,
  own = [],
  unread = false,
  onChanged,
}: SchedulesProps) {
  const t = useCopy(COPY);
  const { language } = useLocale();
  const baseId = useId();

  const [data, setData] = useState<SchedulesSnapshot | null>(initialData ?? null);
  /* `fromRead`: the next read that succeeds takes it away; the refusal of a change stays until the next change. */
  const [error, setError] = useState<{ text: string; fromRead?: boolean } | null>(null);
  const [busy, setBusy] = useState(false);

  const [mode, setMode] = useState<ScheduleMode>("interval");
  const [minutes, setMinutes] = useState("15");
  const [dailyAt, setDailyAt] = useState("09:00");
  const [timeZone, setTimeZone] = useState(browserZone);
  const [order, setOrder] = useState("");
  const heldRequest = useRef<{ key: string; id: string } | null>(null);
  const lastRead = useRef(0);

  const reload = useCallback(
    async (signal?: AbortSignal) => {
      // Only the latest read counts: one started before a change would undo it on the screen.
      const read = ++lastRead.current;
      try {
        const snapshot = await getSchedules(memberId, signal);
        if (read !== lastRead.current) return;
        setData(keepSame<SchedulesSnapshot | null>(snapshot));
        setError((shown) => (shown?.fromRead ? null : shown));
      } catch (err) {
        if (left(signal) || read !== lastRead.current) return;
        const text = err instanceof Error && !signal?.aborted ? err.message : t.loadFailed;
        setError((shown) => (shown && !shown.fromRead ? shown : { text, fromRead: true }));
      }
    },
    [memberId, t.loadFailed],
  );

  // A schedule runs on the server: an open one is read again so that what it did shows by itself.
  useEffect(() => pollVisible(30_000, reload), [reload]);

  /** A change of the schedules: the screen is busy, the list is read again, a refusal is shown. */
  async function run(change: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await change();
      onChanged?.();
      await reload();
    } catch (err) {
      setError({ text: err instanceof Error ? err.message : t.saveFailed });
    } finally {
      setBusy(false);
    }
  }

  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (!order.trim() || busy) return;
    const when =
      mode === "interval"
        ? { minutes: Number.parseInt(minutes, 10) }
        : { at: dailyAt.trim(), timeZone: timeZone.trim() };
    const form = { agentId: memberId, order: order.trim(), ...when };
    await run(async () => {
      heldRequest.current = requestForForm(heldRequest.current, JSON.stringify(form));
      await scheduleTask({ ...form, requestId: heldRequest.current.id });
      heldRequest.current = null;
      setOrder("");
    });
  }

  const onPatch = (id: string, patch: Parameters<typeof updateSchedule>[1]) =>
    run(async () => {
      await updateSchedule(id, patch);
    });

  const onDelete = (id: string) =>
    run(async () => {
      await deleteSchedule(id);
      // The deleted one may be what the held request made: the same form again is a new schedule.
      heldRequest.current = null;
    });

  return (
    <CutFrame as="section" className={styles.panel} aria-labelledby={`${baseId}-title`}>
      <header className={styles.header}>
        <div className={styles.titleGroup}>
          <h3 id={`${baseId}-title`} className={styles.title}>
            {t.title}
          </h3>
        </div>
      </header>

      {paused && <Notice>{t.pausedBanner}</Notice>}
      {data && !data.workerConnected && <Notice>{t.offlineWorker}</Notice>}
      {data && error && <Notice error>{error.text}</Notice>}

      {!data ? (
        <Loading text={t.loading} error={error?.text} onRetry={() => void reload()} />
      ) : data.plans.length + own.length === 0 ? (
        !unread && <p className={styles.empty}>{t.empty}</p>
      ) : (
        <ul className={styles.list}>
          {data.plans.map((plan) => {
            const effectiveHold = plan.holdReason ?? (plan.profileChanged ? "profile_changed" : undefined);
            const letter = plan.lastLetter && t.letter[plan.lastLetter];
            return (
              <li
                key={plan.id}
                className={`${styles.plan} ${effectiveHold ? styles.planHeld : ""}`}
              >
                <div className={styles.planTop}>
                  <div className={styles.badges}>
                    <span className={styles.scheduleLabel}>{scheduleHeading(plan, t)}</span>
                    {!plan.enabled && <Badge>{t.disabled}</Badge>}
                    {letter && <Badge>{letter}</Badge>}
                  </div>
                  <div className={styles.actions}>
                    {plan.profileChanged && (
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
                </div>

                {plan.order && <p className={styles.orderText}>{plan.order}</p>}
                {effectiveHold && <p className={styles.warning}>{t.hold[effectiveHold] ?? t.hold.unrecognized}</p>}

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
          {own.map((item) => (
            <OwnPlan
              key={`${item.agentId}/${item.id}`}
              item={item}
              t={t}
              format={(ms) => formatTimestamp(ms, language)}
              busy={busy}
              onDelete={() => void run(() => deleteOwn(item.agentId, item.id))}
            />
          ))}
        </ul>
      )}
      {unread && <p className={styles.empty}>{t.unreadOwn}</p>}

      {data && (
        <form className={styles.form} onSubmit={(e) => void onSubmit(e)}>
          <div className={styles.row}>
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
                required
                value={minutes}
                disabled={busy}
                onChange={(e) => setMinutes(e.target.value)}
              />
            ) : (
              <>
                <Field
                  label={t.timeLabel}
                  type="time"
                  required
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
              disabled={busy || !order.trim() || !data.workerConnected}
            >
              {busy ? t.saving : t.addButton}
            </Button>
          </div>
        </form>
      )}

    </CutFrame>
  );
}
