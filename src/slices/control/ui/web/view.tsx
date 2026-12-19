import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type MouseEvent,
  type ReactNode,
} from "react";
import type { Feature } from "@contract";
import { Badge, Button, CutFrame, Notice } from "#controls";
import { useCopy, type Copy } from "#locale";
import {
  createCompanyClockController,
  formatClock,
  type ClockError,
  type CompanyClockController,
  type CompanyClockOptions,
} from "./clock";
import styles from "./control.module.css";

export type { CompanyClockOptions } from "./clock";

export type CompanyClock = {
  paused: boolean;
  seconds: number;
  request: (pause: boolean) => void;
  dialog: ReactNode;
  ready: boolean;
};

type ControlCopy = {
  title: string;
  body: string;
  cancel: string;
  confirm: string;
  pausing: string;
  conflict: string;
  failed: string;
  statusPaused: string;
  statusRunning: string;
  pauseAction: string;
  resumeAction: string;
  clockLabel: string;
};

const copy: Copy<ControlCopy> = {
  en: {
    title: "Pause all company work?",
    body: "The company clock will freeze, cancellable requests will stop, and no new tasks or timers will start until you resume.",
    cancel: "Cancel",
    confirm: "Pause work",
    pausing: "Pausing…",
    conflict: "Company state changed in another tab. Review the status and try again.",
    failed: "Could not pause company work. Check the connection and try again.",
    statusPaused: "Paused",
    statusRunning: "Running",
    pauseAction: "Pause",
    resumeAction: "Resume",
    clockLabel: "Company clock",
  },
  ru: {
    title: "Приостановить работу всей компании?",
    body: "Часы компании остановятся, отменяемые запросы прекратятся, а новые задачи и таймеры не запустятся до явного возобновления.",
    cancel: "Отмена",
    confirm: "Остановить работу",
    pausing: "Остановка…",
    conflict: "Состояние компании изменилось в другой вкладке. Проверьте статус и повторите действие.",
    failed: "Не удалось приостановить работу компании. Проверьте соединение и повторите попытку.",
    statusPaused: "На паузе",
    statusRunning: "В работе",
    pauseAction: "Остановить",
    resumeAction: "Продолжить",
    clockLabel: "Время компании",
  },
  "pt-BR": {
    title: "Pausar todo o trabalho da empresa?",
    body: "O relógio da empresa será congelado, solicitações canceláveis serão interrompidas e novas tarefas ou temporizadores não iniciarão até você retomar.",
    cancel: "Cancelar",
    confirm: "Pausar trabalho",
    pausing: "Pausando…",
    conflict: "O estado da empresa mudou em outra aba. Verifique o status e tente novamente.",
    failed: "Não foi possível pausar o trabalho da empresa. Verifique a conexão e tente novamente.",
    statusPaused: "Pausado",
    statusRunning: "Em andamento",
    pauseAction: "Pausar",
    resumeAction: "Retomar",
    clockLabel: "Relógio da empresa",
  },
};

export type PauseDialogProps = {
  open: boolean;
  busy: boolean;
  error: ClockError;
  onCancel: () => void;
  onConfirm: () => void;
};

export function PauseDialog({ open, busy, error, onCancel, onConfirm }: PauseDialogProps) {
  const t = useCopy(copy);
  const titleId = useId();
  const bodyId = useId();
  const actionsRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    actionsRef.current?.querySelector("button")?.focus({ preventScroll: true });
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && !busy) {
        event.preventDefault();
        onCancel();
      }
    }
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [open, busy, onCancel]);

  if (!open) return null;

  const errorMessage = error === "conflict" ? t.conflict : error === "failed" ? t.failed : null;

  function onBackdropClick(event: MouseEvent<HTMLDivElement>) {
    if (event.target === event.currentTarget && !busy) {
      onCancel();
    }
  }

  return (
    <div className={styles.backdrop} onClick={onBackdropClick}>
      <CutFrame
        as="section"
        className={styles.modal}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={bodyId}
      >
        <h2 id={titleId} className={styles.title}>
          {t.title}
        </h2>
        <p id={bodyId} className={styles.body}>
          {t.body}
        </p>
        {errorMessage && <Notice error>{errorMessage}</Notice>}
        <div ref={actionsRef} className={styles.actions}>
          <Button variant="secondary" disabled={busy} onClick={onCancel}>
            {t.cancel}
          </Button>
          <Button variant="danger" disabled={busy} onClick={onConfirm}>
            {busy ? t.pausing : t.confirm}
          </Button>
        </div>
      </CutFrame>
    </div>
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

  const state = useSyncExternalStore(controller.subscribe, controller.getState, controller.getState);

  useEffect(() => {
    controller.updateOptions({ hosted, owner, initialElapsed, started: isStarted });
  }, [controller, hosted, owner, initialElapsed, isStarted]);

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

  const dialog = useMemo<ReactNode>(
    () =>
      state.confirmOpen ? (
        <PauseDialog
          open={state.confirmOpen}
          busy={state.busy}
          error={state.error}
          onCancel={onCancel}
          onConfirm={onConfirm}
        />
      ) : null,
    [state.confirmOpen, state.busy, state.error, onCancel, onConfirm],
  );

  return { state, request, dialog };
}

export function useCompanyClock(options: CompanyClockOptions): CompanyClock {
  const { state, request, dialog } = useClockInternal(options);
  return {
    paused: state.paused,
    seconds: state.seconds,
    request,
    dialog,
    ready: state.ready,
  };
}

export default function View(_props: Feature) {
  const t = useCopy(copy);
  const { state, request, dialog } = useClockInternal({
    hosted: true,
    owner: true,
    initialElapsed: 0,
  });
  return (
    <>
      <CutFrame as="section" className={styles.panel} aria-label={t.clockLabel}>
        <Badge>{state.paused ? t.statusPaused : t.statusRunning}</Badge>
        <span className={styles.clock}>{formatClock(state.seconds)}</span>
        {state.ready && state.canControl && (
          <Button
            variant={state.paused ? "primary" : "danger"}
            onClick={() => request(!state.paused)}
          >
            {state.paused ? t.resumeAction : t.pauseAction}
          </Button>
        )}
      </CutFrame>
      {dialog}
    </>
  );
}
