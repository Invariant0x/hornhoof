import type { Copy } from "#locale";

const en = {
  discuss: "Discuss",
  brief: "Proposed plan",
};

export const officerWords: Copy<typeof en> = {
  en,
  ru: {
    discuss: "Обсудить",
    brief: "Предложенный план",
  },
  "pt-BR": {
    discuss: "Conversar",
    brief: "Plano proposto",
  },
};
