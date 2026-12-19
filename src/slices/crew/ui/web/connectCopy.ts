import type { Copy } from "#locale";
const english = {
  choose: "Choose a provider",

  personal: "Personal subscriptions",
  models: "Your models",
  automatic: "Automatic",
  duplicateName: "This name is in use. Choose another.",
  plans: {
    claude: "Pro / Max",
    codex: "Device code",
    kimi: "Device code",
    glm: "Z.ai key",
    antigravity: "Google AI",
    custom_api: "Key + URL",
    local_model: "Via OpenCode",
  },
  live: "Connect",
  connectionName: "Connection name",

  noProvider: "Provider sign-in is unavailable here. Open the installed app to connect an account.",
  missingAgent: "The selected agent is no longer available.",
  linkUnavailable: "Only the owner on this installation can connect an account.",
  noOwner: "Your account is unavailable. Sign in again.",
  noInstallation: "The current installation is unavailable. Check the connection and try again.",
  skip: "Skip",
  back: "Back",

  owner: "Owner",
  device: "Computer",
  offline: "Offline",
  note: "A subscription lets your crew work. You can skip this and connect later.",

  missingName: "Enter a connection name.",
  error: "Could not connect. Check your settings and try again.",
};
export type ConnectionCopy = typeof english;
export const connectionCopy: Copy<ConnectionCopy> = {
  en: english,
  ru: {
    choose: "Выберите провайдера",

    personal: "Личные подписки",
    models: "Свои модели",
    automatic: "Автоматически",
    duplicateName: "Название уже используется. Укажите другое.",
    plans: {
      claude: "Pro / Max",
      codex: "Код входа",
      kimi: "Код входа",
      glm: "Ключ Z.ai",
      antigravity: "Google AI",
      custom_api: "Ключ и URL",
      local_model: "Через OpenCode",
    },
    live: "Подключить",
    connectionName: "Название подключения",

    noProvider:
      "Вход к провайдеру здесь недоступен. Откройте установленное приложение для подключения аккаунта.",
    missingAgent: "Выбранный агент больше недоступен.",
    linkUnavailable: "Подключить аккаунт может только владелец на этом устройстве.",
    noOwner: "Ваш аккаунт недоступен. Войдите снова.",
    noInstallation: "Установка недоступна. Проверьте соединение и попробуйте снова.",
    skip: "Пропустить",
    back: "Назад",

    owner: "Владелец",
    device: "Компьютер",
    offline: "Не в сети",
    note: "Подписка нужна, чтобы экипаж мог работать. Подключить можно и позже.",

    missingName: "Введите название подключения.",
    error: "Не удалось подключиться. Проверьте настройки и попробуйте снова.",
  },
  "pt-BR": {
    choose: "Escolha um provedor",

    personal: "Assinaturas pessoais",
    models: "Seus modelos",
    automatic: "Automático",
    duplicateName: "Esse nome já está em uso. Escolha outro.",
    plans: {
      claude: "Pro / Max",
      codex: "Código",
      kimi: "Código",
      glm: "Chave Z.ai",
      antigravity: "Google AI",
      custom_api: "Chave e URL",
      local_model: "Via OpenCode",
    },
    live: "Conectar",
    connectionName: "Nome da conexão",

    noProvider:
      "O acesso ao provedor está indisponível aqui. Abra o aplicativo instalado para conectar uma conta.",
    missingAgent: "O agente selecionado não está mais disponível.",
    linkUnavailable: "Somente o proprietário pode conectar uma conta nesta instalação.",
    noOwner: "Sua conta está indisponível. Faça login novamente.",
    noInstallation: "A instalação atual está indisponível. Verifique sua conexão e tente de novo.",
    skip: "Pular",
    back: "Voltar",

    owner: "Responsável",
    device: "Computador",
    offline: "Offline",
    note: "A assinatura permite que a tripulação trabalhe. Você pode conectar depois.",

    missingName: "Informe o nome da conexão.",
    error: "Não foi possível conectar. Confira as configurações e tente de novo.",
  },
};
