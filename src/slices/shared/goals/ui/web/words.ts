import type { Copy } from "#locale";

const en = {
  showBoard: "Preview layout",
  applyBoard: "Apply layout",
  invalidBoard: "This layout could not be verified. Please ask for a revision.",
};

export const boardWords: Copy<typeof en> = {
  en,
  ru: {
    showBoard: "Посмотреть сводку",
    applyBoard: "Применить",
    invalidBoard: "Не удалось проверить макет. Попросите изменить предложение.",
  },
  "pt-BR": {
    showBoard: "Ver painel",
    applyBoard: "Aplicar painel",
    invalidBoard: "Não foi possível validar o painel. Peça uma revisão.",
  },
};
