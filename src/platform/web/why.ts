import type { Copy } from "#locale";

/**
 * Why a letter waits or a terminal does not open: the server's code in the person's words. One list for every screen;
 * a code nobody knows says only that it waits.
 */
const words = {
  en: {
    opening: "The terminal is still opening.",
    memory: "The computer is out of memory.",
    sign_in: "The subscription needs a sign-in.",
    account: "The subscription has ended or gives no access to this program.",
    question: "The agent’s program asks a question.",
    client: "The agent’s program does not start.",
    paused: "Work is paused.",
    excluded: "The agent is not on the crew.",
    no_subscription: "No subscription is assigned, or it is off.",
    away: "The agent’s computer does not answer.",
    outdated: "The agent’s computer runs an older version.",
    file: "A file could not be passed to the agent.",
    limit: "The limit is used up for now.",
    downloading: "The agent’s program is still downloading.",
    no_client: "The agent’s program is not installed.",
    unknown: "Waiting.",
  },
  ru: {
    opening: "Терминал ещё открывается.",
    memory: "На компьютере не хватает памяти.",
    sign_in: "Нужен вход в подписку.",
    account: "Подписка закончилась или не даёт доступа к этой программе.",
    question: "Программа агента задаёт вопрос.",
    client: "Программа агента не запускается.",
    paused: "Работа на паузе.",
    excluded: "Агента нет в экипаже.",
    no_subscription: "Подписка не назначена или выключена.",
    away: "Компьютер агента не отвечает.",
    outdated: "На компьютере агента старая версия.",
    file: "Не удалось передать файл агенту.",
    limit: "Лимит пока исчерпан.",
    downloading: "Программа агента ещё скачивается.",
    no_client: "Программа агента не установлена.",
    unknown: "Ждёт.",
  },
  "pt-BR": {
    opening: "O terminal ainda está abrindo.",
    memory: "Falta memória no computador.",
    sign_in: "É preciso entrar na assinatura.",
    account: "A assinatura acabou ou não dá acesso a este programa.",
    question: "O programa do agente faz uma pergunta.",
    client: "O programa do agente não inicia.",
    paused: "O trabalho está pausado.",
    excluded: "O agente não está na tripulação.",
    no_subscription: "Nenhuma assinatura atribuída, ou ela está desligada.",
    away: "O computador do agente não responde.",
    outdated: "O computador do agente está com uma versão antiga.",
    file: "Não foi possível passar um arquivo ao agente.",
    limit: "O limite acabou por enquanto.",
    downloading: "O programa do agente ainda está baixando.",
    no_client: "O programa do agente não está instalado.",
    unknown: "Aguardando.",
  },
};

export type WhyWords = Readonly<Record<keyof (typeof words)["en"], string>>;
export const whyWords: Copy<WhyWords> = words;
export const whyText = (words: WhyWords, code: string) => (Object.hasOwn(words, code) ? words[code as keyof WhyWords] : undefined);
