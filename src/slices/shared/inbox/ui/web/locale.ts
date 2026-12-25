import type { Copy } from "#locale";

export type InboxCopy = {
  title: string;
  selectAgent: string;
  emptyDirectory: string;
  emptyLetters: string;
  loading: string;
  loadError: string;
  loadMore: string;
  from: { chat: string; lounge: string; group: string };
  /** A quiet mark on the letter the agent reads now. */
  reading: string;
};

export const inboxCopy: Copy<InboxCopy> = {
  ru: {
    title: "Входящие",
    selectAgent: "Получатель",
    emptyDirectory: "Выберите агента.",
    emptyLetters: "Очередь пуста.",
    loadError: "Не удалось обновить очередь.",
    loading: "Загрузка ящика…",
    loadMore: "Показать ранее",
    from: { chat: "Чат", lounge: "Курилка", group: "Группа" },
    reading: "читает",
  },
  en: {
    title: "Inbox",
    selectAgent: "Recipient",
    emptyDirectory: "Select an agent.",
    emptyLetters: "The queue is empty.",
    loadError: "Could not refresh the queue.",
    loading: "Loading mailbox…",
    loadMore: "Load older",
    from: { chat: "Chat", lounge: "Lounge", group: "Group" },
    reading: "reading",
  },
  "pt-BR": {
    title: "Caixa de entrada do agente",
    selectAgent: "Destinatário",
    emptyDirectory: "Selecione um agente.",
    emptyLetters: "Fila vazia.",
    loadError: "Não foi possível atualizar a fila.",
    loading: "Carregando caixa…",
    loadMore: "Carregar anteriores",
    from: { chat: "Conversa", lounge: "Sala de descanso", group: "Grupo" },
    reading: "lendo",
  },
};
