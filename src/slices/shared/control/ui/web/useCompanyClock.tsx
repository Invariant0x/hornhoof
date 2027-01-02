import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { Button, CutFrame, Modal, Notice } from "#controls";
import { useCopy, type Copy } from "#locale";
import {
  createCompanyClockController,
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
};

const copy: Copy<ControlCopy> = {
  en: {
    title: "Pause all work on the ship?",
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
  },
  ru: {
    title: "Приостановить всю работу на корабле?",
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
  },
  "pt-BR": {
    title: "Pausar todo o trabalho da nave?",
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
  },
};

export type ClockDialogProps = {
  state: Pick<ClockViewState, "confirmOpen" | "busy" | "error" | "outcomeUnknown" | "canControl">;
  onCancel: () => void;
  onConfirm: () => void;
  onRetry: () => void;
};

/**
 * The window the clock has to show now, if any: the question before a pause, or why a resume failed.
 * Escape and a click outside close it unless a request is on its way.
 */
export function ClockDialog({ state, onCancel, onConfirm, onRetry }: ClockDialogProps) {
  const t = useCopy(copy);
  const titleId = useId();
  const bodyId = useId();
  const { confirmOpen, busy, error, outcomeUnknown, canControl } = state;
  if (!confirmOpen && !error) return null;

  const pauseState = outcomeUnknown ? null : confirmOpen ? t.notPaused : t.stillPaused;
  const failure = error ? (pauseState ? `${pauseState} ${t[error]}` : t[error]) : null;

  return (
    <Modal
      className={styles.backdrop}
      aria-labelledby={titleId}
      aria-describedby={confirmOpen ? bodyId : undefined}
      onClose={() => {
        if (!busy) onCancel();
      }}
    >
      <CutFrame as="section" className={styles.modal}>
        <h2 id={titleId} className={styles.title}>
          {confirmOpen ? t.title : t.resumeTitle}
        </h2>
        {confirmOpen && (
          <p id={bodyId} className={styles.body}>
            {t.body}
          </p>
        )}
        {failure && <Notice error>{failure}</Notice>}
        <div className={styles.actions}>
          <Button variant="secondary" disabled={busy} onClick={onCancel}>
            {confirmOpen ? t.cancel : t.close}
          </Button>
          <Button
            variant={confirmOpen ? "danger" : "primary"}
            disabled={busy || !canControl}
            onClick={confirmOpen ? onConfirm : onRetry}
          >
            {confirmOpen ? (busy ? t.pausing : t.confirm) : t.retry}
          </Button>
        </div>
      </CutFrame>
    </Modal>
  );
}

export function useCompanyClock({ hosted, owner, initialElapsed, started }: CompanyClockOptions): CompanyClock {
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

  const dialog = useMemo<ReactNode>(
    () =>
      confirmOpen || error ? (
        <ClockDialog
          state={{ confirmOpen, busy, error, outcomeUnknown, canControl }}
          onCancel={() => controller.cancelPause()}
          onConfirm={() => void controller.confirmPause()}
          onRetry={() => controller.request(false)}
        />
      ) : null,
    [controller, confirmOpen, busy, error, outcomeUnknown, canControl],
  );

  return { paused, canControl, useSeconds, request, dialog };
}
