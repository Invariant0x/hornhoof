import { messengerWords } from "#controls";
import { useCopy, type Copy } from "#locale";

const shared = messengerWords("Telegram");

type Words = {
  title: string;
  inSettings: string;
  /** The connector's label while the owner still has to connect the bot. */
  connectSetup: string;
  loading: string;
  noBot: string;
  link: string;
  linkHint: string;
  openTelegram: string;
  codeLabel: string;
  expires: string;
  confirm: (name: string, id: number) => string;
  confirmNamed: (name: string, username: string) => string;
  confirmHint: string;
  /** `name` is the Telegram name of the account, empty when the service gave none. */
  linked: (name: string) => string;
  unlink: string;
  answerHint: string;
  bot: string;
  token: string;
  tokenHint: string;
  connect: string;
  disconnect: string;
  repeat: string;
  repeatHint: string;
  repeated: string;
  makeGroup: string;
  addBot: string;
  open: string;
  people: string;
  revoke: string;
  notReady: string;
  errors: Record<string, string>;
};

const en: Words = {
  ...shared.en,
  confirmNamed: (name, username) => `Confirm Telegram ${name}, @${username}`,
  title: "Telegram",
  connectSetup: "Connect Telegram",
  noBot: "The owner has not connected a Telegram bot yet.",
  link: "Link Telegram",
  linkHint: "Open the bot and press Start. Then confirm your account here.",
  openTelegram: "Open in Telegram",
  codeLabel: "Or send the bot",
  expires: "The code works once for 10 minutes.",
  confirmHint: "Confirm only if this is your own Telegram account.",
  linked: (name) => (name ? `Linked to Telegram: ${name}` : "Telegram account linked"),
  answerHint: "Write to an agent in its topic or reply to its message.",
  bot: "Bot",
  token: "Bot token from @BotFather",
  connect: "Connect bot",
  disconnect: "Disconnect bot",
  repeatHint: "Everybody you add to this chat will see Smoking Room and all departments.",
  makeGroup: "Create a group in Telegram and turn on topics in it.",
  addBot: "Add the bot to that group",
  notReady: "The server is still starting.",
  errors: {
    ...shared.en.errors,
    no_bot: "No bot is connected.",
    external_address: "Telegram is set up only from the address of the app itself, not through a public link.",
    token_invalid: "Telegram did not accept this token.",
    telegram_unreachable: "Telegram cannot be reached. Try again.",
    no_private_storage: "This installation has no private folder for the token.",
    no_request: "Telegram has not sent this code yet, or the request expired.",
    telegram_taken: "This Telegram account is linked to another profile.",
    not_linked: "Link Telegram first.",
    membership_unverified: "Your membership could not be verified yet.",
    membership_unavailable: "It is not known yet who sees this. Retrying automatically.",
    private_topics_off: "Turn on topics in private chats for the bot in @BotFather.",
    rate_limited: "Telegram asks to wait. We go on by ourselves.",
    not_forum: "Turn on topics in this supergroup.",
    bot_not_admin: "Make the bot an admin of the group.",
    no_topic_rights: "Give the bot the right to manage topics.",
    no_supergroup: "Add the bot to your supergroup first.",
    not_added_by_owner: "Remove the bot from the group and add it yourself from your linked Telegram account.",
    topic_gone: "The topic was deleted. We will make it again ourselves.",
    chat_gone: "The bot was removed from this chat.",
    bot_taken: "Another program is reading this bot’s updates.",
    token_revoked: "The bot token was revoked. Connect the bot again; waiting messages are kept.",
    too_many_messages: "Too many messages in a row.",
    forbidden: "Not allowed.",
    unauthorized: "Sign in first.",
    bad_request: "The request was not understood.",
    not_found: "Not found.",
  },
};

const ru: Words = {
  ...shared.ru,
  confirmNamed: (name, username) => `Подтвердить Telegram ${name}, @${username}`,
  title: "Telegram",
  connectSetup: "Подключить Telegram",
  noBot: "Владелец ещё не подключил Telegram-бота.",
  link: "Связать с Telegram",
  linkHint: "Откройте бота и нажмите «Старт». Затем подтвердите аккаунт здесь.",
  openTelegram: "Открыть в Telegram",
  codeLabel: "Или отправьте боту",
  expires: "Код действует один раз, 10 минут.",
  confirmHint: "Подтверждайте, только если это ваш Telegram.",
  linked: (name) => (name ? `Привязан Telegram: ${name}` : "Аккаунт Telegram привязан"),
  answerHint: "Агенту пишите в его тему или ответом на его сообщение.",
  bot: "Бот",
  token: "Токен бота от @BotFather",
  connect: "Подключить бота",
  disconnect: "Отключить бота",
  repeatHint: "Все, кого вы добавите в этот чат, увидят «Курилку» и все отделы.",
  makeGroup: "Создайте в Telegram группу и включите в ней темы.",
  addBot: "Добавить бота в эту группу",
  notReady: "Сервер ещё запускается.",
  errors: {
    ...shared.ru.errors,
    no_bot: "Бот не подключён.",
    external_address: "Telegram настраивается только с адреса самого приложения, не по публичной ссылке.",
    token_invalid: "Telegram не принял этот токен.",
    telegram_unreachable: "Telegram недоступен. Повторите.",
    no_private_storage: "У установки нет закрытой папки для токена.",
    no_request: "Telegram ещё не прислал этот код, или заявка истекла.",
    telegram_taken: "Этот Telegram привязан к другому профилю.",
    not_linked: "Сначала свяжите Telegram.",
    membership_unverified: "Членство пока не подтверждено.",
    membership_unavailable: "Пока неизвестно, кому это видно. Пробуем снова сами.",
    private_topics_off: "Включите боту темы в личных чатах в @BotFather.",
    rate_limited: "Telegram просит подождать. Продолжим сами.",
    not_forum: "Включите темы в этой супергруппе.",
    bot_not_admin: "Сделайте бота админом группы.",
    no_topic_rights: "Дайте боту право управлять темами.",
    no_supergroup: "Сначала добавьте бота в свою супергруппу.",
    not_added_by_owner: "Удалите бота из группы и добавьте его сами с привязанного аккаунта Telegram.",
    topic_gone: "Тема удалена. Сделаем её заново сами.",
    chat_gone: "Бота убрали из этого чата.",
    bot_taken: "Обновления этого бота читает другая программа.",
    token_revoked: "Токен бота отозван. Подключите бота заново — ожидающие сообщения сохранены.",
    too_many_messages: "Слишком много сообщений подряд.",
    forbidden: "Нет доступа.",
    unauthorized: "Сначала войдите.",
    bad_request: "Запрос не понят.",
    not_found: "Не найдено.",
  },
};

const pt: Words = {
  ...shared["pt-BR"],
  confirmNamed: (name, username) => `Confirmar Telegram ${name}, @${username}`,
  title: "Telegram",
  connectSetup: "Conectar o Telegram",
  noBot: "O proprietário ainda não conectou um bot do Telegram.",
  link: "Vincular Telegram",
  linkHint: "Abra o bot e toque em Iniciar. Depois confirme sua conta aqui.",
  openTelegram: "Abrir no Telegram",
  codeLabel: "Ou envie ao bot",
  expires: "O código vale uma vez por 10 minutos.",
  confirmHint: "Confirme só se esta for a sua conta do Telegram.",
  linked: (name) => (name ? `Vinculado ao Telegram: ${name}` : "Conta do Telegram vinculada"),
  answerHint: "Escreva ao agente no tópico dele ou respondendo à mensagem dele.",
  bot: "Bot",
  token: "Token do bot do @BotFather",
  connect: "Conectar bot",
  disconnect: "Desconectar bot",
  repeatHint: "Todos que você adicionar a este chat verão o Fumódromo e todos os departamentos.",
  makeGroup: "Crie um grupo no Telegram e ative os tópicos nele.",
  addBot: "Adicionar o bot a esse grupo",
  notReady: "O servidor ainda está iniciando.",
  errors: {
    ...shared["pt-BR"].errors,
    no_bot: "Nenhum bot conectado.",
    external_address: "O Telegram se configura só pelo endereço do próprio app, não por um link público.",
    token_invalid: "O Telegram não aceitou este token.",
    telegram_unreachable: "O Telegram não responde. Tente de novo.",
    no_private_storage: "Esta instalação não tem pasta privada para o token.",
    no_request: "O Telegram ainda não enviou este código, ou o pedido expirou.",
    telegram_taken: "Esta conta do Telegram está vinculada a outro perfil.",
    not_linked: "Vincule o Telegram primeiro.",
    membership_unverified: "Sua participação ainda não foi verificada.",
    membership_unavailable: "Ainda não se sabe quem vê isto. Tentamos de novo sozinhos.",
    private_topics_off: "Ative no @BotFather os tópicos em conversas privadas para o bot.",
    rate_limited: "O Telegram pede para esperar. Continuamos sozinhos.",
    not_forum: "Ative os tópicos neste supergrupo.",
    bot_not_admin: "Torne o bot admin do grupo.",
    no_topic_rights: "Dê ao bot o direito de gerenciar tópicos.",
    no_supergroup: "Primeiro adicione o bot ao seu supergrupo.",
    not_added_by_owner: "Remova o bot do grupo e adicione-o você mesmo pela sua conta do Telegram vinculada.",
    topic_gone: "O tópico foi apagado. Vamos criá-lo de novo.",
    chat_gone: "O bot foi removido deste chat.",
    bot_taken: "Outro programa está lendo as atualizações deste bot.",
    token_revoked: "O token do bot foi revogado. Conecte o bot de novo; as mensagens em espera são mantidas.",
    too_many_messages: "Mensagens demais seguidas.",
    forbidden: "Sem acesso.",
    unauthorized: "Entre primeiro.",
    bad_request: "A solicitação não foi entendida.",
    not_found: "Não encontrado.",
  },
};

export const words: Copy<Words> = { en, ru, "pt-BR": pt };

export function useTelegramText() {
  return useCopy(words);
}

export function errorText(t: Words, code: string | null): string | null {
  if (!code) return null;
  return t.errors[code] ?? t.errors.failed ?? code;
}
