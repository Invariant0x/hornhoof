import type { Copy } from "#locale";

// Operational UI only. No lines of dialogue are authored by the client.
const en = {
  busy: "Waiting for the previous request to finish.",
  longPrompt: "The request is too long. Shorten the message or profile instructions.",
  invalid: "The model’s proposal is incomplete or invalid. Ask the first officer to make the plan again.",
  criteria: "Readiness criteria",
  access: "Check the first officer’s subscription and access.",
  limit: "The provider’s request limit was reached. Try again later.",
  offline: "No response. Check the subscription and the agent’s inbox before trying again.",
  cancelled: "Discussion closed.",
  opening: "The first officer opens the conversation",
  review: "Review plan",
  department: "Department",
};

export const mission: Copy<typeof en> = {
  en,
  ru: {
    busy: "Ожидается ответ на предыдущий запрос.",
    longPrompt: "Запрос слишком длинный. Сократите сообщение или инструкции профиля.",
    invalid: "Предложение модели неполное или с ошибкой. Попросите старпома подготовить план заново.",
    criteria: "Критерий готовности",
    access: "Проверьте подписку и доступ старпома.",
    limit: "Достигнут лимит запросов провайдера. Повторите позже.",
    offline: "Нет ответа. Перед повторной отправкой проверьте подписку и входящие сотрудника.",
    cancelled: "Обсуждение закрыто.",
    opening: "Старпом открывает разговор",
    review: "Посмотреть план",
    department: "Отдел",
  },
  "pt-BR": {
    busy: "Aguardando a resposta à solicitação anterior.",
    longPrompt: "A solicitação está longa demais. Encurte a mensagem ou as instruções do perfil.",
    invalid: "A proposta do modelo veio incompleta ou inválida. Peça ao imediato que faça o plano novamente.",
    criteria: "Critério de prontidão",
    access: "Confira a assinatura e o acesso do imediato.",
    limit: "O limite de solicitações do provedor foi atingido. Tente novamente mais tarde.",
    offline: "Sem resposta. Verifique a assinatura e a caixa de entrada do agente antes de tentar de novo.",
    cancelled: "Conversa encerrada.",
    opening: "O imediato abre a conversa",
    review: "Ver plano",
    department: "Departamento",
  },
};
