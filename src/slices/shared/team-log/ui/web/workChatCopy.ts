import type { Copy } from "#locale";
import type { Via } from "./workChatState";

/** A messaging service's button: `setup` is not connected yet; `ready`, `linked` and `error` as the service says. */
export type ServiceState = "setup" | "ready" | "linked" | "error";

type Words = {
  chat: string;
  agents: string;
  search: string;
  noAgents: string;
  noMatch: string;
  connect: string;
  pick: (name: string) => string;
  meeting: (count: number) => string;
  choose: string;
  online: string;
  offline: string;
  task: string;
  subscription: string;
  terminal: string;
  profile: string;
  exclude: string;
  back: string;
  loading: string;
  loadError: string;
  retry: string;
  empty: string;
  input: string;
  send: string;
  deferred: string;
  delivered: string;
  read: string;
  paused: string;
  you: string;
  groups: string;
  newGroup: string;
  createGroup: string;
  groupName: string;
  createFailed: string;
  departments: string;
  members: (count: number) => string;
  outsider: string;
  showAll: string;
  /** The way back from a messaging service's panel to the conversations. */
  toChats: string;
  /** The label of a group line from a linked messenger. */
  via: Readonly<Record<Via, string>>;
  groupMeeting: string;
  services: string;
  serviceState: (state: Exclude<ServiceState, "setup">) => string;
  unread: (count: number) => string;
};

export const workChatCopy: Copy<Words> = {
  en: {
    chat: "Communications",
    agents: "Agents",
    search: "Search agents",
    noAgents: "No agents yet.",
    noMatch: "No agent matches.",
    connect: "Connect an agent",
    pick: (name) => "Add " + name + " to a meeting",
    meeting: (count) => (count ? "Meeting (" + count + ")" : "Meeting"),
    choose: "Choose an agent.",
    online: "Online",
    offline: "Offline",
    task: "Task",
    subscription: "Subscription",
    terminal: "Terminal",
    profile: "Profile",
    exclude: "Remove from crew",
    back: "Back",
    loading: "Loading conversation…",
    loadError: "The conversation did not load.",
    retry: "Try again",
    empty: "Write the first message.",
    input: "Message",
    send: "Send",
    deferred: "In the queue",
    delivered: "Delivered",
    read: "Read",
    paused: "Work is paused: messages cannot be sent.",
    you: "You",
    groups: "Groups",
    newGroup: "New group",
    createGroup: "Create group",
    groupName: "Group name",
    createFailed: "Could not create the group.",
    departments: "Departments",
    members: (count) => (count === 1 ? "1 member" : count + " members"),
    outsider: "Not in this group",
    showAll: "Show in full",
    toChats: "Back to chats",
    via: { telegram: "via Telegram", slack: "via Slack" },
    groupMeeting: "Meeting with the department",
    services: "Messaging services",
    serviceState: (state) => ({ ready: "connect", linked: "connected", error: "error" })[state],
    unread: (count) => (count === 1 ? "1 unread message" : count + " unread messages"),
  },
  ru: {
    chat: "Центр связи",
    agents: "Агенты",
    search: "Поиск агента",
    noAgents: "Агентов пока нет.",
    noMatch: "Никто не найден.",
    connect: "Подключить агента",
    pick: (name) => "Позвать " + name + " на совещание",
    meeting: (count) => (count ? "Совещание (" + count + ")" : "Совещание"),
    choose: "Выберите агента.",
    online: "В сети",
    offline: "Не в сети",
    task: "Задача",
    subscription: "Подписка",
    terminal: "Терминал",
    profile: "Профиль",
    exclude: "Исключить из команды",
    back: "Назад",
    loading: "Загружаю переписку…",
    loadError: "Переписка не загрузилась.",
    retry: "Повторить",
    empty: "Напишите первое сообщение.",
    input: "Сообщение",
    send: "Отправить",
    deferred: "В очереди",
    delivered: "Доставлено",
    read: "Прочитано",
    paused: "Работа на паузе: сообщения не отправляются.",
    you: "Вы",
    groups: "Группы",
    newGroup: "Новая группа",
    createGroup: "Создать группу",
    groupName: "Название группы",
    createFailed: "Не удалось создать группу.",
    departments: "Отделы",
    members: (count) => {
      const rule = new Intl.PluralRules("ru").select(count);
      return count + (rule === "one" ? " участник" : rule === "few" ? " участника" : " участников");
    },
    outsider: "Не из этой группы",
    showAll: "Показать полностью",
    toChats: "К диалогам",
    via: { telegram: "из Telegram", slack: "из Slack" },
    groupMeeting: "Совещание отдела",
    services: "Сервисы связи",
    serviceState: (state) => ({ ready: "подключить", linked: "подключён", error: "ошибка" })[state],
    unread: (count) => count + (new Intl.PluralRules("ru").select(count) === "one" ? " непрочитанное" : " непрочитанных"),
  },
  "pt-BR": {
    chat: "Comunicações",
    agents: "Agentes",
    search: "Buscar agente",
    noAgents: "Ainda não há agentes.",
    noMatch: "Nenhum agente encontrado.",
    connect: "Conectar um agente",
    pick: (name) => "Chamar " + name + " para uma reunião",
    meeting: (count) => (count ? "Reunião (" + count + ")" : "Reunião"),
    choose: "Escolha um agente.",
    online: "Online",
    offline: "Offline",
    task: "Tarefa",
    subscription: "Assinatura",
    terminal: "Terminal",
    profile: "Perfil",
    exclude: "Remover da equipe",
    back: "Voltar",
    loading: "Carregando conversa…",
    loadError: "A conversa não carregou.",
    retry: "Tentar de novo",
    empty: "Escreva a primeira mensagem.",
    input: "Mensagem",
    send: "Enviar",
    deferred: "Na fila",
    delivered: "Entregue",
    read: "Lida",
    paused: "O trabalho está pausado: não é possível enviar mensagens.",
    you: "Você",
    groups: "Grupos",
    newGroup: "Novo grupo",
    createGroup: "Criar grupo",
    groupName: "Nome do grupo",
    createFailed: "Não foi possível criar o grupo.",
    departments: "Departamentos",
    members: (count) => (count === 1 ? "1 participante" : count + " participantes"),
    outsider: "Fora deste grupo",
    showAll: "Mostrar tudo",
    toChats: "Voltar às conversas",
    via: { telegram: "via Telegram", slack: "via Slack" },
    groupMeeting: "Reunião do departamento",
    services: "Serviços de mensagens",
    serviceState: (state) => ({ ready: "conectar", linked: "conectado", error: "erro" })[state],
    unread: (count) => (count === 1 ? "1 mensagem não lida" : count + " mensagens não lidas"),
  },
};
