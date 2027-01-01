import type { Copy } from "#locale";

// Operational UI only. No lines of dialogue are authored by the client.
const en = {
  captain: "Captain",
  criteria: "Readiness criteria",
  review: "Review plan",
  department: "Department",
};

export const mission: Copy<typeof en> = {
  en,
  ru: {
    captain: "Капитан",
    criteria: "Критерий готовности",
    review: "Посмотреть план",
    department: "Отдел",
  },
  "pt-BR": {
    captain: "Capitão",
    criteria: "Critério de prontidão",
    review: "Ver plano",
    department: "Departamento",
  },
};
