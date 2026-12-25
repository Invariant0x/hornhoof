import { messengerWords } from "#controls";
import { useCopy, type Copy } from "#locale";

const shared = messengerWords("Telegram");

type Words = {
  title: string;
  inSettings: string;
  /** The connector's label while the owner still has to connect the bot. */
  connectSetup: string;
  loading: string;
  save: string;
  openBot: string;
  bot: string;
  token: string;
  tokenHint: string;
  connect: string;
  disconnect: string;
  open: string;
  notReady: string;
  stillInGroup: string;
  errors: Record<string, string>;
};

const en: Words = {
  ...shared.en,
  title: "Telegram",
  connectSetup: "Connect Telegram",
  inSettings: "Write your Telegram nick in your settings.",
  save: "Save",
  openBot: "Open the bot",
  bot: "Bot",
  token: "Bot token from @BotFather",
  connect: "Connect bot",
  disconnect: "Disconnect bot",
  notReady: "The server is still starting.",
  stillInGroup: "{name} is still in the Telegram group. Give the bot the right to remove members, or remove them yourself.",
  errors: {
    ...shared.en.errors,
    no_bot: "No bot is connected.",
    token_invalid: "Telegram did not accept this token.",
    telegram_unreachable: "Telegram cannot be reached. Try again.",
    no_private_storage: "This installation has no private folder for the token.",
    telegram_taken: "This Telegram account is linked to another profile.",
    not_linked: "Write your Telegram nick and press Start in the bot.",
    nick_invalid: "This is not a Telegram nick.",
    membership_unavailable: "It is not known yet who sees this. Retrying automatically.",
    private_topics_off: "Turn on topics in private chats for the bot in @BotFather.",
    rate_limited: "Telegram asks to wait. We go on by ourselves.",
    not_forum: "Turn on topics in this supergroup.",
    bot_not_admin: "Make the bot an admin of the group.",
    no_topic_rights: "Give the bot the right to manage topics.",
    no_supergroup: "Press Start in the bot and choose your group with its button.",
    not_added_by_owner: "Press Start in the bot and choose this group with its button.",
    topic_gone: "The topic was deleted. We will make it again ourselves.",
    chat_gone: "The bot was removed from this chat.",
    bot_taken: "Another program is reading this bot’s updates.",
    token_revoked: "The bot token was revoked. Connect the bot again; waiting messages are kept.",
    forbidden: "Not allowed.",
    unauthorized: "Sign in first.",
    bad_request: "The request was not understood.",
    not_found: "Not found.",
  },
};

const ru: Words = {
  ...shared.ru,
  title: "Telegram",
  connectSetup: "Подключить Telegram",
  inSettings: "Свой ник Telegram впишите в настройках.",
  save: "Сохранить",
  openBot: "Открыть бота",
  bot: "Бот",
  token: "Токен бота от @BotFather",
  connect: "Подключить бота",
  disconnect: "Отключить бота",
  notReady: "Сервер ещё запускается.",
  stillInGroup: "{name} всё ещё в группе Telegram. Дайте боту право удалять участников или уберите этого человека сами.",
  errors: {
    ...shared.ru.errors,
    no_bot: "Бот не подключён.",
    token_invalid: "Telegram не принял этот токен.",
    telegram_unreachable: "Telegram недоступен. Повторите.",
    no_private_storage: "У установки нет закрытой папки для токена.",
    telegram_taken: "Этот Telegram привязан к другому профилю.",
    not_linked: "Впишите свой ник Telegram и нажмите Start у бота.",
    nick_invalid: "Это не ник Telegram.",
    membership_unavailable: "Пока неизвестно, кому это видно. Пробуем снова сами.",
    private_topics_off: "Включите боту темы в личных чатах в @BotFather.",
    rate_limited: "Telegram просит подождать. Продолжим сами.",
    not_forum: "Включите темы в этой супергруппе.",
    bot_not_admin: "Сделайте бота админом группы.",
    no_topic_rights: "Дайте боту право управлять темами.",
    no_supergroup: "Нажмите Start у бота и выберите свою группу его кнопкой.",
    not_added_by_owner: "Нажмите Start у бота и выберите эту группу его кнопкой.",
    topic_gone: "Тема удалена. Сделаем её заново сами.",
    chat_gone: "Бота убрали из этого чата.",
    bot_taken: "Обновления этого бота читает другая программа.",
    token_revoked: "Токен бота отозван. Подключите бота заново — ожидающие сообщения сохранены.",
    forbidden: "Нет доступа.",
    unauthorized: "Сначала войдите.",
    bad_request: "Запрос не понят.",
    not_found: "Не найдено.",
  },
};

const pt: Words = {
  ...shared["pt-BR"],
  title: "Telegram",
  connectSetup: "Conectar o Telegram",
  inSettings: "Escreva o seu nick do Telegram nas suas configurações.",
  save: "Salvar",
  openBot: "Abrir o bot",
  bot: "Bot",
  token: "Token do bot do @BotFather",
  connect: "Conectar bot",
  disconnect: "Desconectar bot",
  notReady: "O servidor ainda está iniciando.",
  stillInGroup: "{name} continua no grupo do Telegram. Dê ao bot o direito de remover membros ou remova essa pessoa.",
  errors: {
    ...shared["pt-BR"].errors,
    no_bot: "Nenhum bot conectado.",
    token_invalid: "O Telegram não aceitou este token.",
    telegram_unreachable: "O Telegram não responde. Tente de novo.",
    no_private_storage: "Esta instalação não tem pasta privada para o token.",
    telegram_taken: "Esta conta do Telegram está vinculada a outro perfil.",
    not_linked: "Escreva o seu nick do Telegram e toque em Start no bot.",
    nick_invalid: "Isto não é um nick do Telegram.",
    membership_unavailable: "Ainda não se sabe quem vê isto. Tentamos de novo sozinhos.",
    private_topics_off: "Ative no @BotFather os tópicos em conversas privadas para o bot.",
    rate_limited: "O Telegram pede para esperar. Continuamos sozinhos.",
    not_forum: "Ative os tópicos neste supergrupo.",
    bot_not_admin: "Torne o bot admin do grupo.",
    no_topic_rights: "Dê ao bot o direito de gerenciar tópicos.",
    no_supergroup: "Toque em Start no bot e escolha o seu grupo com o botão dele.",
    not_added_by_owner: "Toque em Start no bot e escolha este grupo com o botão dele.",
    topic_gone: "O tópico foi apagado. Vamos criá-lo de novo.",
    chat_gone: "O bot foi removido deste chat.",
    bot_taken: "Outro programa está lendo as atualizações deste bot.",
    token_revoked: "O token do bot foi revogado. Conecte o bot de novo; as mensagens em espera são mantidas.",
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
