import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import type { Feature } from "@contract";
import { Badge, Button, CutFrame, Modal, Notice } from "#controls";
import { useCopy, type Copy } from "#locale";
import {
  createCompanyClockController,
  formatClock,
  type ClockError,
  type ClockViewState,
  type CompanyClockController,
  type CompanyClockOptions,
} from "./clock";
import styles from "./control.module.css";

export type CompanyClock = {
  paused: boolean;
  /** The company's time, as a hook: only the component that reads it is drawn again each second. */
  useSeconds: () => number;
  request: (pause: boolean) => void;
  dialog: ReactNode;
  ready: boolean;
  /** The server's decision: only the captain may pause or resume. */
  canControl: boolean;
};

type ControlCopy = {
  title: string;
  body: string;
  cancel: string;
  confirm: string;
  pausing: string;
  conflict: string;
  storage: string;
  server: string;
  refused: string;
  connection: string;
  notPaused: string;
  stillPaused: string;
  resumeTitle: string;
  close: string;
  retry: string;
  statusPaused: string;
  statusRunning: string;
  pauseAction: string;
  resumeAction: string;
  clockLabel: string;
};

const copy: Copy<ControlCopy> = {
  en: {
    title: "Pause all company work?",
    body: "The clock and cancellable requests stop. New tasks and timers wait until you resume.",
    cancel: "Cancel",
    confirm: "Pause work",
    pausing: "Pausing…",
    conflict: "The state changed in another tab. Check and try again.",
    storage: "The project is out of space. Free some and try again.",
    server: "Server error. Try again.",
    refused: "The server refused the action. Reload the page and try again.",
    connection: "No answer from the server. Check the connection and try again.",
    notPaused: "Work was not paused.",
    stillPaused: "Work is still paused.",
    resumeTitle: "Resume work",
    close: "Close",
    retry: "Try again",
    statusPaused: "Paused",
    statusRunning: "Running",
    pauseAction: "Pause",
    resumeAction: "Resume",
    clockLabel: "Company clock",
  },
  ru: {
    title: "Приостановить работу всей компании?",
    body: "Остановятся часы и запросы, которые можно отменить. Новые задачи и таймеры не запустятся, пока не продолжите.",
    cancel: "Отмена",
    confirm: "Остановить работу",
    pausing: "Остановка…",
    conflict: "Состояние изменилось в другой вкладке. Проверьте и повторите.",
    storage: "В проекте нет места. Освободите и повторите.",
    server: "Ошибка сервера. Повторите.",
    refused: "Сервер отклонил действие. Обновите страницу и повторите.",
    connection: "Нет ответа от сервера. Проверьте соединение и повторите.",
    notPaused: "Работа не остановлена.",
    stillPaused: "Работа всё ещё на паузе.",
    resumeTitle: "Продолжить работу",
    close: "Закрыть",
    retry: "Повторить",
    statusPaused: "На паузе",
    statusRunning: "В работе",
    pauseAction: "Остановить",
    resumeAction: "Продолжить",
    clockLabel: "Время компании",
  },
  "pt-BR": {
    title: "Pausar todo o trabalho da empresa?",
    body: "O relógio e as solicitações canceláveis param. Novas tarefas e timers só depois de retomar.",
    cancel: "Cancelar",
    confirm: "Pausar trabalho",
    pausing: "Pausando…",
    conflict: "O estado mudou em outra aba. Confira e tente de novo.",
    storage: "O projeto está sem espaço. Libere e tente de novo.",
    server: "Erro no servidor. Tente de novo.",
    refused: "O servidor recusou a ação. Recarregue a página e tente novamente.",
    connection: "O servidor não respondeu. Verifique a conexão e tente novamente.",
    notPaused: "O trabalho não foi pausado.",
    stillPaused: "O trabalho continua pausado.",
    resumeTitle: "Retomar trabalho",
    close: "Fechar",
    retry: "Tentar novamente",
    statusPaused: "Pausado",
    statusRunning: "Em andamento",
    pauseAction: "Pausar",
    resumeAction: "Retomar",
    clockLabel: "Relógio da empresa",
  },
};

type ClockModalProps = {
  title: string;
  body?: string;
  failure: string | null;
  busy: boolean;
  /** The server no longer lets this session control the pause: only closing is left. */
  denied: boolean;
  cancel: string;
  confirm: string;
  tone: "primary" | "danger";
  onCancel: () => void;
  onConfirm: () => void;
};

/** The one window of the clock. Escape and a click outside close it unless a request is on its way. */
function ClockModal({ title, body, failure, busy, denied, cancel, confirm, tone, onCancel, onConfirm }: ClockModalProps) {
  const titleId = useId();
  const bodyId = useId();

  return (
    <Modal
      className={styles.backdrop}
      aria-labelledby={titleId}
      aria-describedby={body ? bodyId : undefined}
      onClose={() => {
        if (!busy) onCancel();
      }}
    >
      <CutFrame
        as="section"
        className={styles.modal}
      >
        <h2 id={titleId} className={styles.title}>
          {title}
        </h2>
        {body && (
          <p id={bodyId} className={styles.body}>
            {body}
          </p>
        )}
        {failure && <Notice error>{failure}</Notice>}
        <div className={styles.actions}>
          <Button variant="secondary" disabled={busy} onClick={onCancel}>
            {cancel}
          </Button>
          <Button variant={tone} disabled={busy || denied} onClick={onConfirm}>
            {confirm}
          </Button>
        </div>
      </CutFrame>
    </Modal>
  );
}

/** What is with the pause, then why it did not change. Nothing is claimed about the pause when nobody knows. */
function failureText(t: ControlCopy, error: ClockError, pauseState: string | null): string | null {
  if (!error) return null;
  return pauseState ? `${pauseState} ${t[error]}` : t[error];
}

export type PauseDialogProps = {
  open: boolean;
  busy: boolean;
  error: ClockError;
  outcomeUnknown?: boolean;
  canControl?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
};

export function PauseDialog(props: PauseDialogProps) {
  const { open, busy, error, outcomeUnknown, canControl = true, onCancel, onConfirm } = props;
  const t = useCopy(copy);
  if (!open) return null;
  return (
    <ClockModal
      title={t.title}
      body={t.body}
      failure={failureText(t, error, outcomeUnknown ? null : t.notPaused)}
      busy={busy}
      denied={!canControl}
      cancel={t.cancel}
      confirm={busy ? t.pausing : t.confirm}
      tone="danger"
      onCancel={onCancel}
      onConfirm={onConfirm}
    />
  );
}

export type ClockDialogProps = {
  state: Pick<ClockViewState, "confirmOpen" | "busy" | "error" | "outcomeUnknown" | "canControl">;
  onCancel: () => void;
  onConfirm: () => void;
  onRetry: () => void;
};

/** The window the clock has to show now, if any: the question before a pause, or why a resume failed. */
export function ClockDialog({ state, onCancel, onConfirm, onRetry }: ClockDialogProps) {
  const t = useCopy(copy);
  const { confirmOpen, busy, error, outcomeUnknown, canControl } = state;
  if (confirmOpen) {
    return (
      <PauseDialog
        open
        busy={busy}
        error={error}
        outcomeUnknown={outcomeUnknown}
        canControl={canControl}
        onCancel={onCancel}
        onConfirm={onConfirm}
      />
    );
  }
  if (!error) return null;
  return (
    <ClockModal
      title={t.resumeTitle}
      failure={failureText(t, error, outcomeUnknown ? null : t.stillPaused)}
      busy={busy}
      denied={!canControl}
      cancel={t.close}
      confirm={t.retry}
      tone="primary"
      onCancel={onCancel}
      onConfirm={onRetry}
    />
  );
}

function useClockInternal({ hosted, owner, initialElapsed, started }: CompanyClockOptions) {
  const isStarted = started !== false;
  const [controller] = useState<CompanyClockController>(() =>
    createCompanyClockController(
      { hosted, owner, initialElapsed, started: isStarted },
      { autoStart: false },
    ),
  );

  // Field by field: a change of one does not draw those who read another.
  const useField = <K extends keyof ClockViewState>(key: K): ClockViewState[K] => {
    const read = () => controller.getState()[key];
    return useSyncExternalStore(controller.subscribe, read, read);
  };
  const paused = useField("paused");
  const ready = useField("ready");
  const canControl = useField("canControl");
  const confirmOpen = useField("confirmOpen");
  const busy = useField("busy");
  const error = useField("error");
  const outcomeUnknown = useField("outcomeUnknown");
  const [useSeconds] = useState(() => function useSeconds() {
    const read = () => controller.getState().seconds;
    return useSyncExternalStore(controller.subscribe, read, read);
  });

  useEffect(() => {
    controller.updateOptions({ owner, started: isStarted });
  }, [controller, owner, isStarted]);

  useEffect(() => {
    controller.start();
    return () => controller.dispose();
  }, [controller]);

  const request = useCallback(
    (pause: boolean) => {
      controller.request(pause);
    },
    [controller],
  );

  const onCancel = useCallback(() => {
    controller.cancelPause();
  }, [controller]);

  const onConfirm = useCallback(() => {
    void controller.confirmPause();
  }, [controller]);

  const onRetry = useCallback(() => {
    controller.request(false);
  }, [controller]);

  const dialog = useMemo<ReactNode>(
    () =>
      confirmOpen || error ? (
        <ClockDialog
          state={{ confirmOpen, busy, error, outcomeUnknown, canControl }}
          onCancel={onCancel}
          onConfirm={onConfirm}
          onRetry={onRetry}
        />
      ) : null,
    [confirmOpen, busy, error, outcomeUnknown, canControl, onCancel, onConfirm, onRetry],
  );

  return { paused, ready, canControl, useSeconds, request, dialog };
}

export function useCompanyClock(options: CompanyClockOptions): CompanyClock {
  return useClockInternal(options);
}

export default function View(_props: Feature) {
  const t = useCopy(copy);
  const { paused, ready, canControl, useSeconds, request, dialog } = useClockInternal({
    hosted: true,
    owner: true,
    initialElapsed: 0,
  });
  const seconds = useSeconds();
  return (
    <>
      <CutFrame as="section" className={styles.panel} aria-label={t.clockLabel}>
        <Badge>{paused ? t.statusPaused : t.statusRunning}</Badge>
        <span className={styles.clock}>{formatClock(seconds)}</span>
        {ready && canControl && (
          <Button
            variant={paused ? "primary" : "danger"}
            onClick={() => request(!paused)}
          >
            {paused ? t.resumeAction : t.pauseAction}
          </Button>
        )}
      </CutFrame>
      {dialog}
    </>
  );
}
