import { messengerWords } from "#controls";
import { useCopy, type Copy } from "#locale";

const shared = messengerWords("Slack");

export type Words = {
  title: string;
  inSettings: string;
  loading: string;
  noApp: string;
  link: string;
  linkHint: (instruction: string) => string;
  expires: string;
  confirm: (id: string) => string;
  confirmHint: string;
  linked: string;
  unlink: string;
  app: string;
  token: string;
  tokenHint: string;
  connect: string;
  disconnect: string;
  connected: (team: string, bot: string) => string;
  repeat: string;
  repeatHint: string;
  repeated: string;
  open: string;
  moving: string;
  noFiles: string;
  nobody: string;
  refused: (name: string, why: string) => string;
  why: (code: string) => string;
  unknown: (to: string, when: string, start: string | null) => string;
  people: string;
  revoke: string;
  notReady: string;
  connector: string;
  connectorSetup: string;
  create: string;
  createHint: string;
  errors: Record<string, string>;
};

const en: Words = {
  ...shared.en,
  confirm: (id) => `Confirm Slack id ${id}`,
  title: "Slack",
  noApp: "The owner has not connected a Slack app yet.",
  link: "Link Slack",
  linkHint: (instruction) => `Send this to the Hornhoof app in a direct message in Slack: ${instruction}. Then confirm your account here.`,
  expires: "The code works once for 10 minutes.",
  confirmHint: "Confirm only if this Slack is yours.",
  linked: "Slack account linked",
  app: "Slack app",
  token: "Bot token (xoxb-…)",
  connect: "Connect app",
  disconnect: "Disconnect app",
  connected: (team, bot) => `${bot} in ${team}`,
  repeatHint: "The groups of the communication centre and the private talks with the agents go to Slack: the last six lines and everything written after.",
  moving: "Moving…",
  noFiles: "Files go to Slack by their names only: add files:write to the app in Slack and install it again.",
  nobody: "Nobody has linked their Slack yet: each person does it in their settings.",
  refused: (name, why) => `${name ? `«${name}» did not move` : "Not moved"}: ${why}. We try again every minute by ourselves.`,
  why: (code) =>
    ({
      rate_limited: "Slack asks to wait",
      slack_unreachable: "Slack does not answer",
      app_refused: "Slack does not accept the token",
      membership_unavailable: "it is not known yet who may see it",
      restricted_action: "the settings of the workspace forbid it",
    })[code] ?? `Slack refused (${code})`,
  unknown: (to, when, start) => `Unknown whether Slack got a message. To: ${to}, ${when}.${start ? ` “${start}”` : ""}`,
  notReady: "The server is still starting.",
  connector: "Slack",
  connectorSetup: "Connect Slack",
  create: "Create the Slack app",
  createHint: "Press Create and Install to Workspace in Slack, then paste the Bot User OAuth Token here.",
  errors: {
    ...shared.en.errors,
    no_app: "No Slack app is connected.",
    token_invalid: "This is not a bot token (it starts with xoxb-).",
    app_refused: "Slack did not accept this token.",
    service_unavailable: "Slack does not answer. Try again.",
    service_refused: "Slack refused the request.",
    rate_limited: "Slack asks to wait. Try again soon.",
    slack_private_storage_missing: "This installation has no private folder for the token.",
    no_request: "Slack has not sent this code yet, or the request expired.",
    slack_taken: "This Slack account is linked to another profile.",
    token_revoked: "The app token was revoked. Connect the app again; waiting messages are kept.",
    slack_unreachable: "Slack does not answer.",
    forbidden: "No access.",
  },
};

const ru: Words = {
  ...shared.ru,
  confirm: (id) => `Подтвердить Slack id ${id}`,
  title: "Slack",
  noApp: "Владелец ещё не подключил приложение Slack.",
  link: "Привязать Slack",
  linkHint: (instruction) => `Отправьте приложению Hornhoof личным сообщением в Slack: ${instruction}. Затем подтвердите аккаунт здесь.`,
  expires: "Код действует один раз 10 минут.",
  confirmHint: "Подтверждайте, только если это ваш Slack.",
  linked: "Аккаунт Slack привязан",
  app: "Приложение Slack",
  token: "Токен бота (xoxb-…)",
  connect: "Подключить приложение",
  disconnect: "Отключить приложение",
  connected: (team, bot) => `${bot} в ${team}`,
  repeatHint: "В Slack уйдут группы Центра связи и личные разговоры с агентами: последние шесть строк и всё, что будет написано дальше.",
  moving: "Переносим…",
  noFiles: "Файлы уходят в Slack только названиями: добавьте приложению в Slack право files:write и установите его заново.",
  nobody: "Ещё никто не привязал свой Slack: каждый делает это в своих настройках.",
  refused: (name, why) => `${name ? `«${name}» не перенесено` : "Не перенесено"}: ${why}. Пробуем снова сами раз в минуту.`,
  why: (code) =>
    ({
      rate_limited: "Slack просит подождать",
      slack_unreachable: "Slack не отвечает",
      app_refused: "Slack не принимает токен",
      membership_unavailable: "пока неизвестно, кому это видно",
      restricted_action: "настройки рабочего пространства это запрещают",
    })[code] ?? `Slack отказал (${code})`,
  unknown: (to, when, start) => `Неизвестно, дошло ли сообщение до Slack. Кому: ${to}, ${when}.${start ? ` «${start}»` : ""}`,
  notReady: "Сервер ещё запускается.",
  connector: "Slack",
  connectorSetup: "Подключить Slack",
  create: "Создать приложение Slack",
  createHint: "Нажмите в Slack Create и Install to Workspace, затем вставьте сюда Bot User OAuth Token.",
  errors: {
    ...shared.ru.errors,
    no_app: "Приложение Slack не подключено.",
    token_invalid: "Это не токен бота (он начинается с xoxb-).",
    app_refused: "Slack не принял этот токен.",
    service_unavailable: "Slack не отвечает. Повторите.",
    service_refused: "Slack отклонил запрос.",
    rate_limited: "Slack просит подождать. Повторите чуть позже.",
    slack_private_storage_missing: "В этой установке нет закрытой папки для токена.",
    no_request: "Slack ещё не прислал этот код, или запрос истёк.",
    slack_taken: "Этот аккаунт Slack привязан к другому профилю.",
    token_revoked: "Токен приложения отозван. Подключите приложение заново — ожидающие сообщения сохранены.",
    slack_unreachable: "Slack не отвечает.",
    forbidden: "Нет доступа.",
  },
};

const pt: Words = {
  ...shared["pt-BR"],
  confirm: (id) => `Confirmar Slack id ${id}`,
  title: "Slack",
  noApp: "O proprietário ainda não conectou um app do Slack.",
  link: "Vincular Slack",
  linkHint: (instruction) => `Envie ao app Hornhoof em mensagem direta no Slack: ${instruction}. Depois confirme sua conta aqui.`,
  expires: "O código vale uma vez por 10 minutos.",
  confirmHint: "Confirme só se este Slack for seu.",
  linked: "Conta do Slack vinculada",
  app: "App do Slack",
  token: "Token do bot (xoxb-…)",
  connect: "Conectar app",
  disconnect: "Desconectar app",
  connected: (team, bot) => `${bot} em ${team}`,
  repeatHint: "Os grupos da central de comunicação e as conversas particulares com os agentes vão para o Slack: as últimas seis linhas e tudo o que for escrito depois.",
  moving: "Movendo…",
  noFiles: "Os arquivos vão para o Slack só pelo nome: adicione files:write ao app no Slack e instale-o de novo.",
  nobody: "Ninguém vinculou o Slack ainda: cada pessoa faz isso nas próprias configurações.",
  refused: (name, why) => `${name ? `«${name}» não foi movido` : "Não foi movido"}: ${why}. Tentamos de novo sozinhos a cada minuto.`,
  why: (code) =>
    ({
      rate_limited: "o Slack pede para esperar",
      slack_unreachable: "o Slack não responde",
      app_refused: "o Slack não aceita o token",
      membership_unavailable: "ainda não se sabe quem pode ver",
      restricted_action: "as configurações do workspace proíbem",
    })[code] ?? `o Slack recusou (${code})`,
  unknown: (to, when, start) => `Não se sabe se a mensagem chegou ao Slack. Para: ${to}, ${when}.${start ? ` “${start}”` : ""}`,
  notReady: "O servidor ainda está iniciando.",
  connector: "Slack",
  connectorSetup: "Conectar Slack",
  create: "Criar o app do Slack",
  createHint: "No Slack, pressione Create e Install to Workspace e cole aqui o Bot User OAuth Token.",
  errors: {
    ...shared["pt-BR"].errors,
    no_app: "Nenhum app do Slack conectado.",
    token_invalid: "Isto não é um token de bot (começa com xoxb-).",
    app_refused: "O Slack não aceitou este token.",
    service_unavailable: "O Slack não responde. Tente de novo.",
    service_refused: "O Slack recusou o pedido.",
    rate_limited: "O Slack pede para esperar. Tente de novo logo.",
    slack_private_storage_missing: "Esta instalação não tem pasta privada para o token.",
    no_request: "O Slack ainda não enviou este código, ou o pedido expirou.",
    slack_taken: "Esta conta do Slack está vinculada a outro perfil.",
    token_revoked: "O token do app foi revogado. Conecte o app de novo; as mensagens em espera são mantidas.",
    slack_unreachable: "O Slack não responde.",
    forbidden: "Sem acesso.",
  },
};

export const words: Copy<Words> = { en, ru, "pt-BR": pt };

export function useSlackText() {
  return useCopy(words);
}
