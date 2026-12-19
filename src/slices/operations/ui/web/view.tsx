import { useCallback, useEffect, useMemo, useState } from "react";
import type { Directory, Feature } from "@contract";
import { Badge, Button, CutFrame, Notice } from "#controls";
import { useCopy, useLocale, type Copy, type Language } from "#locale";
import {
  DEFAULT_ENDPOINT,
  checkWatch,
  getWatch,
  type EscalationLevel,
  type Issue,
  type IssueKind,
  type RecoveryAction,
  type RecoveryStatus,
  type SignalSource,
  type Watch,
  type WatchStatus,
} from "./client";
import styles from "./operations.module.css";

export { checkWatch, getWatch, parseWatch } from "./client";
export type {
  Escalation,
  EscalationLevel,
  Issue,
  IssueKind,
  IssueStatus,
  Recovery,
  RecoveryAction,
  RecoveryStatus,
  SignalSource,
  SignalState,
  Watch,
  WatchOptions,
  WatchStatus,
} from "./client";

export type OperationsProps = Partial<Feature> & {
  memberId?: string;
  paused?: boolean;
  onTalk?: (id: string) => void;
  initialWatch?: Watch;
  directory?: Directory;
};

type Dict = {
  title: string;
  loading: string;
  checkNow: string;
  checking: string;
  askHelp: string;
  notHired: string;
  idle: string;
  allClear: string;
  lastCheck: string;
  nextCheck: string;
  lastProgress: string;
  subject: string;
  occurrences: string;
  tasks: string;
  observationLost: string;
  paidBlocked: string;
  verifiedHistory: string;
  verifiedAt: string;
  ownerTarget: string;

  source: Record<SignalSource, string>;
  status: Record<WatchStatus, string>;
  kind: Record<IssueKind, string>;
  action: Record<RecoveryAction, string>;
  recovery: Record<RecoveryStatus, string>;
  escalation: Record<EscalationLevel, string>;
};

const COPY: Copy<Dict> = {
  ru: {
    title: "Операционный контроль",
    loading: "Загрузка состояния дежурного…",
    checkNow: "Проверить сейчас",
    checking: "Проверка…",
    askHelp: "Попросить помощи",
    notHired: "Дежурный с навыком ops-task-watch не нанят. Обход включится после найма.",
    idle: "Дежурный нанят и ждёт первой проверки.",
    allClear: "Активных проблем не обнаружено.",
    lastCheck: "Последняя проверка",
    nextCheck: "Следующая",
    lastProgress: "Подтверждённый прогресс",
    subject: "Объект",
    occurrences: "Повторов",
    tasks: "Задачи",
    observationLost: "Сигнал наблюдения пропал; восстановление не подтверждено.",
    paidBlocked: "Автоповтор платных запросов и автоподтверждение отключены.",
    verifiedHistory: "Подтверждённые восстановления",
    verifiedAt: "Подтверждено",
    ownerTarget: "владелец",

    source: {
      agent: "Агент",
      terminal: "Терминал",
      subscription: "Подписка",
      machine: "Компьютер",
      phone: "Телефон",
      queue: "Очередь",
      test: "Тест",
    },
    status: {
      not_hired: "Не нанят",
      idle: "Ожидание",
      ok: "Норма",
      attention: "Внимание",
      escalated: "Эскалация",
    },
    kind: {
      agent_silent: "Агент без прогресса",
      agent_timeout: "Таймаут агента",
      agent_failure: "Сбой агента",
      agent_offline: "Агент недоступен",
      test_stuck: "Зависло тестирование",
      test_failed: "Ошибка тестирования",
      terminal_closed: "Терминал закрыт",
      terminal_error: "Ошибка терминала",
      machine_offline: "Машина не в сети",
      machine_error: "Сбой машины",
      phone_offline: "Телефон не в сети",
      phone_error: "Ошибка телефона",
      subscription_unavailable: "Подписка недоступна",
      subscription_limit: "Лимит подписки",
      sign_in_required: "Требуется вход",
      update_prompt: "Ожидает подтверждения",
      queue_blocked: "Очередь заблокирована",
    },
    action: {
      inspect_and_nudge: "Проверить экран и мягко подтолкнуть без повтора платного запроса",
      reopen_terminal: "Проверить и переоткрыть терминал без автоповтора хода",
      restore_machine: "Восстановить связь с машиной или перевести работу на доступную",
      check_phone: "Проверить телефон вручную (личное устройство владельца)",
      review_subscription: "Проверить статус и лимит подписки вручную",
      confirm_prompt: "Проверить запрос разрешения или обновления вручную",
      sign_in: "Выполнить вход вручную без автоматического ввода учётных данных",
      inspect_test: "Проверить зависший тест и очередь проверок",
      inspect_queue: "Проверить очередь выполнения",
      escalate_to_owner: "Передать факты владельцу для решения",
    },
    recovery: {
      unverified: "Не подтверждено",
      manual_required: "Нужно действие владельца",
      verified: "Подтверждено",
    },
    escalation: {
      operator: "Дежурный",
      manager: "Руководитель",
      owner: "Владелец",
    },
  },
  en: {
    title: "Operations watch",
    loading: "Loading operations status…",
    checkNow: "Check now",
    checking: "Checking…",
    askHelp: "Ask for help",
    notHired: "No agent with ops-task-watch is hired yet. Checks start after hiring.",
    idle: "Operations watcher hired and waiting for the first check.",
    allClear: "No active issues.",
    lastCheck: "Last check",
    nextCheck: "Next check",
    lastProgress: "Confirmed progress",
    subject: "Subject",
    occurrences: "Seen",
    tasks: "Tasks",
    observationLost: "Observation signal disappeared; recovery is not confirmed.",
    paidBlocked: "Automatic paid retries and approvals are blocked.",
    verifiedHistory: "Verified recoveries",
    verifiedAt: "Verified",
    ownerTarget: "owner",

    source: {
      agent: "Agent",
      terminal: "Terminal",
      subscription: "Subscription",
      machine: "Computer",
      phone: "Phone",
      queue: "Queue",
      test: "Test",
    },
    status: {
      not_hired: "Not hired",
      idle: "Idle",
      ok: "OK",
      attention: "Attention",
      escalated: "Escalated",
    },
    kind: {
      agent_silent: "Agent unresponsive",
      agent_timeout: "Agent timeout",
      agent_failure: "Agent failure",
      agent_offline: "Agent offline",
      test_stuck: "Test stuck",
      test_failed: "Test failed",
      terminal_closed: "Terminal closed",
      terminal_error: "Terminal error",
      machine_offline: "Machine offline",
      machine_error: "Machine error",
      phone_offline: "Phone offline",
      phone_error: "Phone error",
      subscription_unavailable: "Subscription unavailable",
      subscription_limit: "Subscription limit",
      sign_in_required: "Sign-in required",
      update_prompt: "Prompt waiting approval",
      queue_blocked: "Queue blocked",
    },
    action: {
      inspect_and_nudge: "Inspect status and nudge without repeating a paid request",
      reopen_terminal: "Inspect and reopen terminal without auto-retrying paid turns",
      restore_machine: "Restore machine link or route work to an online machine",
      check_phone: "Check phone manually (personal owner device)",
      review_subscription: "Review subscription status and plan limit manually",
      confirm_prompt: "Review permission or update prompt manually",
      sign_in: "Complete sign-in manually; credentials are never auto-submitted",
      inspect_test: "Inspect stuck test and check queue",
      inspect_queue: "Inspect execution queue",
      escalate_to_owner: "Escalate facts to owner for decision",
    },
    recovery: {
      unverified: "Unverified",
      manual_required: "Owner action required",
      verified: "Verified",
    },
    escalation: {
      operator: "Operator",
      manager: "Manager",
      owner: "Owner",
    },
  },
  "pt-BR": {
    title: "Controle operacional",
    loading: "Carregando estado operacional…",
    checkNow: "Verificar agora",
    checking: "Verificando…",
    askHelp: "Pedir ajuda",
    notHired: "Nenhum agente com ops-task-watch foi contratado ainda.",
    idle: "Agente contratado e aguardando a primeira verificação.",
    allClear: "Nenhum problema ativo.",
    lastCheck: "Última verificação",
    nextCheck: "Próxima",
    lastProgress: "Progresso confirmado",
    subject: "Alvo",
    occurrences: "Ocorrências",
    tasks: "Tarefas",
    observationLost: "Sinal de observação ausente; recuperação não confirmada.",
    paidBlocked: "Repetição automática paga e aprovações automáticas bloqueadas.",
    verifiedHistory: "Recuperações verificadas",
    verifiedAt: "Verificado",
    ownerTarget: "proprietário",

    source: {
      agent: "Agente",
      terminal: "Terminal",
      subscription: "Assinatura",
      machine: "Computador",
      phone: "Telefone",
      queue: "Fila",
      test: "Teste",
    },
    status: {
      not_hired: "Não contratado",
      idle: "Aguardando",
      ok: "Normal",
      attention: "Atenção",
      escalated: "Escalado",
    },
    kind: {
      agent_silent: "Agente sem progresso",
      agent_timeout: "Tempo esgotado do agente",
      agent_failure: "Falha do agente",
      agent_offline: "Agente offline",
      test_stuck: "Teste travado",
      test_failed: "Falha no teste",
      terminal_closed: "Terminal fechado",
      terminal_error: "Erro no terminal",
      machine_offline: "Máquina offline",
      machine_error: "Falha na máquina",
      phone_offline: "Telefone offline",
      phone_error: "Erro no telefone",
      subscription_unavailable: "Assinatura indisponível",
      subscription_limit: "Limite da assinatura",
      sign_in_required: "Login necessário",
      update_prompt: "Aguardando confirmação",
      queue_blocked: "Fila bloqueada",
    },
    action: {
      inspect_and_nudge: "Inspecionar e destravar sem repetir pedido pago",
      reopen_terminal: "Reabrir terminal sem reenviar turno pago",
      restore_machine: "Restaurar conexão da máquina ou redirecionar trabalho",
      check_phone: "Verificar telefone manualmente (dispositivo pessoal)",
      review_subscription: "Revisar status e limite da assinatura manualmente",
      confirm_prompt: "Revisar pedido de permissão ou atualização manualmente",
      sign_in: "Fazer login manualmente sem enviar credenciais automaticamente",
      inspect_test: "Inspecionar teste travado e fila de verificações",
      inspect_queue: "Inspecionar fila de execução",
      escalate_to_owner: "Encaminhar fatos ao proprietário",
    },
    recovery: {
      unverified: "Não confirmado",
      manual_required: "Ação manual necessária",
      verified: "Confirmado",
    },
    escalation: {
      operator: "Operador",
      manager: "Responsável",
      owner: "Proprietário",
    },
  },
};

export function formatTime(ms: number | undefined, language: Language): string {
  if (ms === undefined) return "—";
  try {
    return new Intl.DateTimeFormat(language, {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
      timeZone: "UTC",
    }).format(new Date(ms));
  } catch {
    return new Date(ms).toISOString().slice(11, 19);
  }
}

type DirectoryResolver = {
  member: (id: string | undefined) => string | undefined;
  subject: (issue: Issue) => string;
  escalation: (item: Issue["escalation"]) => string;
  tasks: (ids: readonly string[]) => string | undefined;
};

function createDirectoryResolver(directory: Directory | undefined, copy: Dict): DirectoryResolver {
  const members = directory?.members ?? [];
  const machine = (id?: string) => directory?.machines.find((m) => m.id === id)?.name.trim();
  function member(id?: string) {
    const person = members.find((m) => m.id === id);
    if (!person?.name.trim()) return undefined;
    const repeated = members.some((m) => m.id !== id && m.name === person.name);
    const detail = repeated && (person.department || person.role);
    return detail ? `${person.name} (${detail})` : person.name;
  }

  function subject({ source, subject: id }: Issue) {
    const label = copy.source[source];
    if (source === "machine") return machine(id) || label;
    if (source === "subscription") {
      const matches = directory?.subscriptions.filter((s) => s.id === id || s.profileId === id) ?? [];
      if (matches.length > 1) return label;
      const account = matches[0];
      if (!account) return member(id) || label;
      const computer = machine(account.machineId);
      return `${label} · ${account.name}` + (computer ? ` (${computer})` : "");
    }
    if (source === "phone" || source === "test") return label;
    return member(id) || label;
  }

  return {
    member,
    subject,
    escalation: (item) => {
      const role = copy.escalation[item.level];
      if (item.target === "owner") {
        return item.level === "owner" ? role : `${role} · ${copy.ownerTarget}`;
      }
      const name = member(item.target);
      return name ? `${role} · ${name}` : role;
    },
    tasks: (ids) => (ids.length > 0 ? String(ids.length) : undefined),
  };
}

function IssueCard({
  issue,
  copy,
  language,
  resolver,
}: {
  issue: Issue;
  copy: Dict;
  language: Language;
  resolver: DirectoryResolver;
}) {
  const escalated = issue.escalation.level !== "operator";
  const subjectLabel = resolver.subject(issue);
  const escalationLabel = resolver.escalation(issue.escalation);
  const tasksLabel = resolver.tasks(issue.taskIds);

  return (
    <li className={`${styles.issue} ${escalated ? styles.issueEscalated : ""}`}>
      <div className={styles.issueTop}>
        <span className={styles.issueKind}>{copy.kind[issue.kind]}</span>
        <span className={styles.issueBadges}>
          <Badge>{copy.recovery[issue.recovery.status]}</Badge>
          <Badge>{escalationLabel}</Badge>
        </span>
      </div>
      <p className={styles.detail}>{copy.action[issue.recovery.action]}</p>
      <div className={styles.facts}>
        <span>
          {copy.subject}: <span className={styles.subject}>{subjectLabel}</span>
        </span>
        {issue.occurrences > 1 && (
          <span>
            {copy.occurrences}: {issue.occurrences}
          </span>
        )}
        {issue.lastConfirmedProgress !== undefined && (
          <span>
            {copy.lastProgress}: {formatTime(issue.lastConfirmedProgress, language)}
          </span>
        )}
        {tasksLabel && (
          <span>
            {copy.tasks}: {tasksLabel}
          </span>
        )}
      </div>
      {issue.observationLost && <span className={styles.warning}>{copy.observationLost}</span>}
      {(issue.recovery.paidRepeatBlocked || issue.recovery.manualRequired) && (
        <span className={styles.policy}>{copy.paidBlocked}</span>
      )}
    </li>
  );
}

export default function View({
  endpoint = DEFAULT_ENDPOINT,
  memberId,
  paused = false,
  onTalk,
  initialWatch,
  directory,
}: OperationsProps) {
  const copy = useCopy(COPY);
  const { language } = useLocale();
  const resolver = useMemo(() => createDirectoryResolver(directory, copy), [directory, copy]);
  const [watch, setWatch] = useState<Watch | null>(initialWatch ?? null);
  const [loading, setLoading] = useState(!initialWatch && !paused);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (paused || initialWatch) return;
    const controller = new AbortController();
    setLoading(true);
    setError(null);
    getWatch(controller.signal, { endpoint, memberId })
      .then((next) => {
        if (!controller.signal.aborted) setWatch(next);
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [endpoint, memberId, paused, initialWatch]);

  const handleCheck = useCallback(() => {
    if (checking) return;
    setChecking(true);
    setError(null);
    checkWatch(undefined, { endpoint, memberId })
      .then(setWatch)
      .catch((err: unknown) => {
        setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => setChecking(false));
  }, [checking, endpoint, memberId]);

  const operatorId = watch?.operatorId ?? (watch?.hired ? memberId : undefined);
  const operatorLabel = operatorId ? (resolver.member(operatorId) ?? copy.escalation.operator) : undefined;
  const canCheck = Boolean(watch?.hired && operatorId);
  const canTalk = Boolean(onTalk && operatorId);

  return (
    <CutFrame as="section" className={styles.panel} aria-label={copy.title}>
      <div className={styles.header}>
        <div className={styles.titleGroup}>
          <h2 className={styles.title}>{copy.title}</h2>
          {watch && <Badge>{copy.status[watch.status]}</Badge>}
          {operatorLabel && <span className={styles.subject}>{operatorLabel}</span>}
        </div>
        <div className={styles.actions}>
          <Button variant="primary" onClick={handleCheck} disabled={checking || !canCheck}>
            {checking ? copy.checking : copy.checkNow}
          </Button>
          {onTalk && (
            <Button
              variant="secondary"
              onClick={() => {
                if (operatorId) onTalk(operatorId);
              }}
              disabled={!canTalk}
            >
              {copy.askHelp}
            </Button>
          )}
        </div>
      </div>

      <Notice error>{error}</Notice>

      {loading && !watch && (
        <p className={styles.empty} role="status">
          {copy.loading}
        </p>
      )}

      {watch && !watch.hired && <p className={styles.empty}>{copy.notHired}</p>}

      {watch && watch.hired && (
        <>
          <ul className={styles.meta}>
            <li className={styles.metaItem}>
              <span className={styles.metaLabel}>{copy.lastCheck}:</span>
              <span>{formatTime(watch.lastCheck, language)}</span>
            </li>
            <li className={styles.metaItem}>
              <span className={styles.metaLabel}>{copy.nextCheck}:</span>
              <span>{formatTime(watch.nextCheck, language)}</span>
            </li>
            {watch.lastConfirmedProgress !== undefined && (
              <li className={styles.metaItem}>
                <span className={styles.metaLabel}>{copy.lastProgress}:</span>
                <span>{formatTime(watch.lastConfirmedProgress, language)}</span>
              </li>
            )}
          </ul>

          {watch.issues.length > 0 ? (
            <ul className={styles.list}>
              {watch.issues.map((issue) => (
                <IssueCard key={issue.id} issue={issue} copy={copy} language={language} resolver={resolver} />
              ))}
            </ul>
          ) : (
            <p className={styles.empty} role="status">
              {watch.lastCheck === undefined ? copy.idle : copy.allClear}
            </p>
          )}

          {watch.history.length > 0 && (
            <div className={styles.history}>
              <h3 className={styles.historyTitle}>{copy.verifiedHistory}</h3>
              <ul className={styles.list}>
                {watch.history.slice(0, 3).map((item) => (
                  <li
                    key={`${item.id}-${item.recovery.verifiedAt ?? item.lastSeenAt}`}
                    className={styles.historyItem}
                  >
                    <span>
                      {copy.kind[item.kind]} ·{" "}
                      <span className={styles.subject}>{resolver.subject(item)}</span>
                    </span>
                    <span>
                      {copy.verifiedAt}: {formatTime(item.recovery.verifiedAt, language)}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
    </CutFrame>
  );
}
