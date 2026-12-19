import type { Copy } from "#locale";

const en = {
  discuss: "Discuss",
  brief: "Proposed plan",
  saved: "Plan approved. Open Tasks to see the next steps.",
  preparing: "Preparing plan…",
  unblock: "Unblock chat without resending",
  unblocked: "Chat unblocked. The failed request was not resent and stays in the inbox history. Write a new message or prepare the plan again.",
  opening: "First officer is preparing a greeting…",
  openingFailed: "The first officer couldn’t start the conversation. You can write first.",
};

export const officerWords: Copy<typeof en> = {
  en,
  ru: {
    discuss: "Обсудить",
    brief: "Предложенный план",
    saved: "План утверждён. Посмотрите шаги в разделе «Задачи».",
    preparing: "Готовим план…",
    unblock: "Разблокировать чат без повторной отправки",
    unblocked: "Чат разблокирован. Неудавшийся запрос не отправлялся повторно и остался в истории входящих. Напишите новое сообщение или подготовьте план снова.",
    opening: "Старпом готовит приветствие…",
    openingFailed: "Старпом не смог начать разговор. Можете написать первым.",
  },
  "pt-BR": {
    discuss: "Conversar",
    brief: "Plano proposto",
    saved: "Plano aprovado. Confira as próximas etapas em Tarefas.",
    preparing: "Preparando plano…",
    unblock: "Desbloquear o chat sem reenviar",
    unblocked: "Chat desbloqueado. A solicitação com falha não foi reenviada e continua no histórico da caixa de entrada. Escreva uma nova mensagem ou prepare o plano de novo.",
    opening: "O imediato está preparando a saudação…",
    openingFailed: "O imediato não conseguiu iniciar a conversa. Você pode escrever primeiro.",
  },
};
