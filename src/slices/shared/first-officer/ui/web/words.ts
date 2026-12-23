import type { Copy } from "#locale";

const en = {
  discuss: "Discuss",
  brief: "Proposed plan",
  saved: "Plan approved. The steps are in Tasks.",
  departmentFailed: "The plan is approved, but the department could not be set up:",
};

export const officerWords: Copy<typeof en> = {
  en,
  ru: {
    discuss: "Обсудить",
    brief: "Предложенный план",
    saved: "План утверждён. Шаги в разделе «Задачи».",
    departmentFailed: "План утверждён, но отдел создать не удалось:",
  },
  "pt-BR": {
    discuss: "Conversar",
    brief: "Plano proposto",
    saved: "Plano aprovado. As etapas estão em Tarefas.",
    departmentFailed: "O plano foi aprovado, mas não foi possível criar o departamento:",
  },
};
