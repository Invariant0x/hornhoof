import type { Copy } from "#locale";
import type { DeliveryState, MailboxStatus } from "./delivery";

export type InboxCopy = {
  title: string;
  selectAgent: string;
  emptyDirectory: string;
  emptyLetters: string;
  loading: string;
  refresh: string;
  markAllRead: string;
  markRead: string;
  readLabel: string;
  unreadLabel: string;
  loadMore: string;
  resumeButton: string;
  resuming: string;
  dismissButton: string;
  dismissing: string;
  resumeBlockedHint: string;
  blockedTitle: string;
  total: string;
  unread: string;
  pending: string;
  abandoned: string;
  responseLabel: string;
  sourcePrefix: string;
  status: Record<MailboxStatus, string>;
  delivery: Record<DeliveryState, string>;
};

export const inboxCopy: Copy<InboxCopy> = {
  ru: {
    title: "Почтовый ящик агента",
    selectAgent: "Получатель",
    emptyDirectory: "Выберите агента для просмотра почтового ящика.",
    emptyLetters: "Писем пока нет.",
    loading: "Загрузка ящика…",
    refresh: "Обновить",
    markAllRead: "Прочитать все",
    markRead: "Прочитано",
    readLabel: "Прочитано",
    unreadLabel: "Новое",
    loadMore: "Показать ранее",
    resumeButton: "Возобновить обработку",
    resuming: "Возобновление…",
    dismissButton: "Снять без повтора",
    dismissing: "Снятие…",
    resumeBlockedHint:
      "Спецкоманда потеряла исходные инструкции. Повтор через обычный чат запрещён — снимите без повтора.",
    blockedTitle: "Обработка остановлена после сбоя",
    total: "Всего",
    unread: "Непрочитано",
    pending: "В очереди",
    abandoned: "Снято",
    responseLabel: "Ответ",
    sourcePrefix: "Источник",
    status: {
      open: "Открыт",
      busy: "В работе",
      blocked: "Заблокирован",
    },
    delivery: {
      pending: "Ожидает",
      claimed: "В работе",
      blocked: "Заблокировано",
      completed: "Обработано",
      abandoned: "Снято без обработки",
    },
  },
  en: {
    title: "Agent Mailbox",
    selectAgent: "Recipient",
    emptyDirectory: "Select an agent to inspect its mailbox.",
    emptyLetters: "No letters yet.",
    loading: "Loading mailbox…",
    refresh: "Refresh",
    markAllRead: "Mark all read",
    markRead: "Mark read",
    readLabel: "Read",
    unreadLabel: "Unread",
    loadMore: "Load older",
    resumeButton: "Resume processing",
    resuming: "Resuming…",
    dismissButton: "Dismiss without retry",
    dismissing: "Dismissing…",
    resumeBlockedHint:
      "Specialized command lost its original instructions. Plain-chat retry is blocked — dismiss without retry.",
    blockedTitle: "Processing paused after ambiguous failure",
    total: "Total",
    unread: "Unread",
    pending: "Queued",
    abandoned: "Abandoned",
    responseLabel: "Reply",
    sourcePrefix: "Source",
    status: {
      open: "Open",
      busy: "Busy",
      blocked: "Blocked",
    },
    delivery: {
      pending: "Queued",
      claimed: "Processing",
      blocked: "Blocked",
      completed: "Completed",
      abandoned: "Abandoned (not processed)",
    },
  },
  "pt-BR": {
    title: "Caixa de entrada do agente",
    selectAgent: "Destinatário",
    emptyDirectory: "Selecione um agente para ver a caixa de entrada.",
    emptyLetters: "Nenhuma mensagem ainda.",
    loading: "Carregando caixa…",
    refresh: "Atualizar",
    markAllRead: "Marcar todas lidas",
    markRead: "Marcar lida",
    readLabel: "Lida",
    unreadLabel: "Nova",
    loadMore: "Carregar anteriores",
    resumeButton: "Retomar processamento",
    resuming: "Retomando…",
    dismissButton: "Descartar sem reenviar",
    dismissing: "Descartando…",
    resumeBlockedHint:
      "Comando especializado perdeu as instruções originais. Reenvio como chat comum bloqueado — descarte sem reenviar.",
    blockedTitle: "Processamento pausado após falha ambígua",
    total: "Total",
    unread: "Não lidas",
    pending: "Na fila",
    abandoned: "Descartadas",
    responseLabel: "Resposta",
    sourcePrefix: "Origem",
    status: {
      open: "Aberta",
      busy: "Em uso",
      blocked: "Bloqueada",
    },
    delivery: {
      pending: "Na fila",
      claimed: "Processando",
      blocked: "Bloqueada",
      completed: "Concluída",
      abandoned: "Descartada (não processada)",
    },
  },
};
