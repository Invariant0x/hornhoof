import type { Copy } from "#locale";

const en = {
  taskHint: "Each completed task earns 3 materials.",
};

export const taskWords: Copy<typeof en> = {
  en,
  ru: {
    taskHint: "За каждую выполненную задачу +3 материала.",
  },
  "pt-BR": {
    taskHint: "Ganhe 3 materiais por tarefa concluída.",
  },
};
