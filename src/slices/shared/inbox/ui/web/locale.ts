import type { Copy } from "#locale";

export type InboxCopy = {
  title: string;
  emptyLetters: string;
  loading: string;
  loadError: string;
  loadMore: string;
  from: { chat: string; lounge: string; group: string };
};

export const inboxCopy: Copy<InboxCopy> = {
  ru: {
    title: "Входящие",
    emptyLetters: "Очередь пуста.",
    loadError: "Не удалось обновить очередь.",
    loading: "Загрузка ящика…",
    loadMore: "Показать ранее",
    from: { chat: "Чат", lounge: "Курилка", group: "Группа" },
  },
  en: {
    title: "Inbox",
    emptyLetters: "The queue is empty.",
    loadError: "Could not refresh the queue.",
    loading: "Loading mailbox…",
    loadMore: "Load older",
    from: { chat: "Chat", lounge: "Lounge", group: "Group" },
  },
  "pt-BR": {
    title: "Caixa de entrada do agente",
    emptyLetters: "Fila vazia.",
    loadError: "Não foi possível atualizar a fila.",
    loading: "Carregando caixa…",
    loadMore: "Carregar anteriores",
    from: { chat: "Conversa", lounge: "Sala de descanso", group: "Grupo" },
  },
};
