import type { Connector } from "#controls";
import type { Copy } from "#locale";
import type { Via } from "./workChatState";

type Words = {
  chat: string;
  agents: string;
  search: string;
  noAgents: string;
  noMatch: string;
  connect: string;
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
  paused: string;
  /** Why a letter to an agent with no subscription did not go. */
  noSubscription: string;
  noAccess: string;
  unavailable: string;
  notSent: string;
  you: string;
  groups: string;
  newGroup: string;
  createGroup: string;
  groupName: string;
  createFailed: string;
  departments: string;
  /** A group's count: the server names its agents, never the people in it. */
  members: (count: number) => string;
  outsider: string;
  showAll: string;
  /** The way back from a messaging service's panel to the conversations. */
  toChats: string;
  /** The label of a group line from a linked messenger. */
  via: Readonly<Record<Via, string>>;
  services: string;
  serviceState: (state: Exclude<Connector["state"], "setup">) => string;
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
    paused: "Work is paused: messages cannot be sent.",
    noSubscription: "Connect a subscription in Team.",
    noAccess: "Only the owner of the project may write to this agent.",
    unavailable: "The machine or subscription is offline.",
    notSent: "The message was not sent.",
    you: "You",
    groups: "Groups",
    newGroup: "New group",
    createGroup: "Create group",
    groupName: "Group name",
    createFailed: "Could not create the group.",
    departments: "Departments",
    members: (count) => (count === 1 ? "1 agent" : count + " agents"),
    outsider: "Not in this group",
    showAll: "Show in full",
    toChats: "Back to chats",
    via: { telegram: "via Telegram", slack: "via Slack" },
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
    paused: "Работа на паузе: сообщения не отправляются.",
    noSubscription: "Подключите подписку в разделе «Команда».",
    noAccess: "Писать этому агенту может только владелец проекта.",
    unavailable: "Машина или подписка сейчас недоступна.",
    notSent: "Сообщение не отправлено.",
    you: "Вы",
    groups: "Группы",
    newGroup: "Новая группа",
    createGroup: "Создать группу",
    groupName: "Название группы",
    createFailed: "Не удалось создать группу.",
    departments: "Отделы",
    members: (count) => {
      const rule = new Intl.PluralRules("ru").select(count);
      return count + (rule === "one" ? " агент" : rule === "few" ? " агента" : " агентов");
    },
    outsider: "Не из этой группы",
    showAll: "Показать полностью",
    toChats: "К диалогам",
    via: { telegram: "из Telegram", slack: "из Slack" },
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
    paused: "O trabalho está pausado: não é possível enviar mensagens.",
    noSubscription: "Conecte uma assinatura em Equipe.",
    noAccess: "Só o proprietário do projeto pode escrever para este agente.",
    unavailable: "A máquina ou a assinatura está indisponível.",
    notSent: "A mensagem não foi enviada.",
    you: "Você",
    groups: "Grupos",
    newGroup: "Novo grupo",
    createGroup: "Criar grupo",
    groupName: "Nome do grupo",
    createFailed: "Não foi possível criar o grupo.",
    departments: "Departamentos",
    members: (count) => (count === 1 ? "1 agente" : count + " agentes"),
    outsider: "Fora deste grupo",
    showAll: "Mostrar tudo",
    toChats: "Voltar às conversas",
    via: { telegram: "via Telegram", slack: "via Slack" },
    services: "Serviços de mensagens",
    serviceState: (state) => ({ ready: "conectar", linked: "conectado", error: "erro" })[state],
    unread: (count) => (count === 1 ? "1 mensagem não lida" : count + " mensagens não lidas"),
  },
};
