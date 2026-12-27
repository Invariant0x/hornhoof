import type { Copy } from "#locale";

const en = {
  title: "Full access",
  log: "Log",
  none: "No commands yet.",
  confirm: "Confirm on that computer.",
  run: "No window there? Run on that computer:",
  failed: "The switch did not change. Try again.",
  copy: "Copy command",
  manual: "Copy the command by hand.",
  // Why a command ended, by the words of the ship's record; the English ones are those words.
  ended: {} as Record<string, string>,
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
    copy: "Скопировать команду",
    manual: "Скопируйте команду вручную.",
    ended: {
      "stopped": "остановлено",
      "too much output was not read": "слишком длинный вывод не прочитан",
      "the helper of the computer is not connected": "помощник на компьютере не подключён",
      "not read": "не прочитано",
      "the line ended": "ход агента кончился",
      "the computer went away": "компьютер пропал из сети",
      "the computer restarted": "компьютер перезагрузился",
      "the computer reconnected": "компьютер подключился заново",
      "the computer was disconnected": "компьютер отключили",
      "access was turned off": "доступ выключен",
      "access was turned off on the computer": "доступ выключили на компьютере",
    },
  },
  "pt-BR": {
    title: "Acesso total",
    log: "Registro",
    none: "Nenhum comando ainda.",
    confirm: "Confirme naquele computador.",
    run: "Sem janela lá? Execute naquele computador:",
    failed: "Não foi possível mudar. Tente novamente.",
    copy: "Copiar comando",
    manual: "Copie o comando manualmente.",
    ended: {
      "stopped": "interrompido",
      "too much output was not read": "saída longa demais não foi lida",
      "the helper of the computer is not connected": "o auxiliar do computador não está conectado",
      "not read": "não lido",
      "the line ended": "a linha foi encerrada",
      "the computer went away": "o computador saiu da rede",
      "the computer restarted": "o computador reiniciou",
      "the computer reconnected": "o computador reconectou",
      "the computer was disconnected": "o computador foi desconectado",
      "access was turned off": "o acesso foi desativado",
      "access was turned off on the computer": "o acesso foi desativado no computador",
    },
  },
};
