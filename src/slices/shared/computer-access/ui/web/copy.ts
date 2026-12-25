import type { Copy } from "#locale";

const en = {
  title: "Full access",
  log: "Log",
  none: "No commands yet.",
  confirm: "Confirm on that computer.",
  run: "No window there? Run on that computer:",
  failed: "The switch did not change. Try again.",
};

export const words: Copy<typeof en> = {
  en,
  ru: {
    title: "Полный доступ",
    log: "Журнал",
    none: "Команд пока не было.",
    confirm: "Подтвердите на том компьютере.",
    run: "Окна там нет? Выполните на том компьютере:",
    failed: "Переключить не получилось. Попробуйте ещё раз.",
  },
  "pt-BR": {
    title: "Acesso total",
    log: "Registro",
    none: "Nenhum comando ainda.",
    confirm: "Confirme naquele computador.",
    run: "Sem janela lá? Execute naquele computador:",
    failed: "Não foi possível mudar. Tente novamente.",
  },
};
