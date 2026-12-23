import type { Copy } from "#locale";

const en = {
  discuss: "Discuss",
  brief: "Proposed plan",
  saved: "Plan approved. The steps are in Tasks.",
  preparing: "Preparing plan…",
  departmentFailed: "The plan is approved, but the department could not be set up:",
};

export const officerWords: Copy<typeof en> = {
  en,
  ru: {
    discuss: "Обсудить",
    brief: "Предложенный план",
    saved: "План утверждён. Шаги в разделе «Задачи».",
    preparing: "Готовим план…",
    departmentFailed: "План утверждён, но отдел создать не удалось:",
  },
  "pt-BR": {
    discuss: "Conversar",
    brief: "Plano proposto",
    saved: "Plano aprovado. As etapas estão em Tarefas.",
    preparing: "Preparando plano…",
    departmentFailed: "O plano foi aprovado, mas não foi possível criar o departamento:",
  },
};
