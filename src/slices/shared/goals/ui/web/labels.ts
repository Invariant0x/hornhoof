import type { Copy } from "#locale";

const en = {
  waiting: "Defining the goal…",
  discuss: "Discuss the goal",
  openOverview: "Open overview",
};
export const copy: Copy<typeof en> = {
  en,
  ru: {
    waiting: "Определяем цель…",
    discuss: "Обсудить цель",
    openOverview: "Открыть сводку",
  },
  "pt-BR": {
    waiting: "Definindo a meta…",
    discuss: "Conversar sobre o objetivo",
    openOverview: "Abrir resumo",
  },
};
