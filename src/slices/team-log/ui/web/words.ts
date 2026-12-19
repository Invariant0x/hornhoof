import type { Copy } from "#locale";

const en = {
  invalidAction: "This proposed action could not be verified. Please ask for a plain reply or a valid proposal.",
  meeting: "Team meeting",
  consentTitle: "Confirm proposed action",
  consentConfirm: "Confirm",
  consentApplySchedule: "Schedule saved.",
  consentSent: "Message delivered.",
  consentPending: "Proposal ready for your confirmation.",
};

export const consentWords: Copy<typeof en> = {
  en,
  ru: {
    invalidAction: "Не удалось проверить предложенное действие. Попросите ответить текстом или уточнить предложение.",
    meeting: "Совещание команды",
    consentTitle: "Подтвердить предложение",
    consentConfirm: "Подтвердить",
    consentApplySchedule: "Расписание сохранено.",
    consentSent: "Сообщение доставлено.",
    consentPending: "Предложение ждёт вашего подтверждения.",
  },
  "pt-BR": {
    invalidAction: "Não foi possível validar a ação proposta. Peça uma resposta em texto ou uma nova proposta.",
    meeting: "Reunião da equipe",
    consentTitle: "Confirmar ação proposta",
    consentConfirm: "Confirmar",
    consentApplySchedule: "Agendamento salvo.",
    consentSent: "Mensagem entregue.",
    consentPending: "Proposta aguardando sua confirmação.",
  },
};
