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
    grok: "SuperGrok",
    custom_api: "Key + URL",
    local_model: "Via OpenCode",
  },
  live: "Connect",
  connectionName: "Connection name",
  localModel: "Local model",

  noProvider: "Sign-in is not available here. Open the installed app.",
  missingAgent: "The selected agent is no longer available.",
  linkUnavailable: "Only the captain can connect an account.",
  noOwner: "Your account is unavailable. Sign in again.",
  noInstallation: "The current installation is unavailable. Check the connection and try again.",
  noComputer: "Add a computer of your own first.",
  skip: "Skip",
  back: "Back",

  device: "Computer",
  offline: "Offline",
  note: "Agents do not work without a connection.",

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
      grok: "SuperGrok",
      custom_api: "Ключ и URL",
      local_model: "Через OpenCode",
    },
    live: "Подключить",
    connectionName: "Название подключения",
    localModel: "Локальная модель",

    noProvider:
      "Здесь войти нельзя. Откройте установленное приложение.",
    missingAgent: "Выбранный агент больше недоступен.",
    linkUnavailable: "Подключить аккаунт может только капитан.",
    noOwner: "Ваш аккаунт недоступен. Войдите снова.",
    noInstallation: "Установка недоступна. Проверьте соединение и попробуйте снова.",
    noComputer: "Сначала добавьте свой компьютер.",
    skip: "Пропустить",
    back: "Назад",

    device: "Компьютер",
    offline: "Не в сети",
    note: "Без подключения агенты не работают.",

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
      grok: "SuperGrok",
      custom_api: "Chave e URL",
      local_model: "Via OpenCode",
    },
    live: "Conectar",
    connectionName: "Nome da conexão",
    localModel: "Modelo local",

    noProvider:
      "Não dá para entrar aqui. Abra o aplicativo instalado.",
    missingAgent: "O agente selecionado não está mais disponível.",
    linkUnavailable: "Somente o capitão pode conectar uma conta.",
    noOwner: "Sua conta está indisponível. Faça login novamente.",
    noInstallation: "A instalação atual está indisponível. Verifique sua conexão e tente de novo.",
    noComputer: "Primeiro adicione um computador seu.",
    skip: "Pular",
    back: "Voltar",

    device: "Computador",
    offline: "Offline",
    note: "Sem uma conexão os agentes não trabalham.",

    missingName: "Informe o nome da conexão.",
    error: "Não foi possível conectar. Confira as configurações e tente de novo.",
  },
};
