import { labels, type Language } from "#locale";
import type { ValidationReason } from "./model";

export const tr = labels({
  "Расстановка оборудования": ["Equipment Layout", "Layout de Equipamentos"],
  "Нет доступных отсеков для расстановки.": [
    "No compartments available for layout editing.",
    "Nenhum compartimento disponível para editar o layout.",
  ],
  "Построенный отсек": ["Compartment", "Compartimento"],
  "Выбор отсека": ["Select compartment", "Selecionar compartimento"],
  "План отсека": ["Compartment plan", "Planta do compartimento"],
  "Предметы на борту": ["Owned Equipment", "Equipamentos a Bordo"],
  "Повернуть на 90°": ["Rotate 90°", "Girar 90°"],
  "Убрать на склад": ["Store", "Guardar"],
  "Вернуть в отсек": ["Recover", "Recuperar"],
  "Перенести в отсек": ["Move to compartment", "Mover para compartimento"],
  Сбросить: ["Reset", "Redefinir"],
  Отмена: ["Cancel", "Cancelar"],
  Закрыть: ["Close", "Fechar"],
  Сохранить: ["Save", "Salvar"],
  "Сохранение…": ["Saving…", "Salvando…"],
  "Планировка сохранена.": ["Layout saved.", "Layout salvo."],
  "Не удалось сохранить планировку.": ["Could not save layout.", "Não foi possível salvar o layout."],
  "Корабль на паузе. Редактирование временно недоступно.": [
    "Ship is paused. Editing is temporarily unavailable.",
    "A nave está pausada. A edição está temporariamente indisponível.",
  ],
  "Перетащите предмет, сдвиньте стрелками или нажмите R для поворота.": [
    "Drag an item, nudge with arrow keys, or press R to rotate.",
    "Arraste um item, ajuste com as setas ou pressione R para girar.",
  ],
  "Нельзя ставить за стеной или вне отсека.": [
    "Cannot place outside the compartment boundary.",
    "Não é possível posicionar fora dos limites do compartimento.",
  ],
  "Место занято стеной или стационарным узлом.": [
    "Blocked by a wall or fixed structure.",
    "Bloqueado por parede ou estrutura fixa.",
  ],
  "Оставьте проход у двери свободным (0.8 м).": [
    "Keep doorway clearance open (0.8 m).",
    "Mantenha a passagem da porta livre (0,8 m).",
  ],
  "Предмет пересекается с другим оборудованием.": [
    "Collides with another piece of equipment.",
    "Colide com outro equipamento.",
  ],
  "В выбранном отсеке нет свободного места для этого предмета.": [
    "No free space for this item in the selected compartment.",
    "Não há espaço livre para este item no compartimento selecionado.",
  ],
  "Недопустимое положение предмета.": [
    "Invalid item position.",
    "Posição inválida do item.",
  ],
  "На складе": ["Stored", "Guardado"],
  "Переставил экипаж": ["Crew moved this", "Movido pela tripulação"],
  Перемещено: ["Moved", "Movido"],
  "Исходное положение": ["Original position", "Posição original"],
  "Свободно": ["Open floor", "Área livre"],
  "Статика": ["Static", "Fixo"],
  "В этом отсеке сейчас нет размещённого оборудования.": [
    "No equipment currently placed in this compartment.",
    "Nenhum equipamento posicionado neste compartimento.",
  ],
  "Есть несохранённые изменения": ["Unsaved changes", "Alterações não salvas"],
  "Проход": ["Doorway", "Porta"],
  "Кресло пилота": ["Pilot Seat", "Assento do Piloto"],
  "Стол в пилотной": ["Cockpit Table", "Mesa da Cabine"],
  "Стол кают-компании": ["Berth Table", "Mesa do Alojamento"],
  "Терминал 1": ["Terminal 1", "Terminal 1"],
  "Терминал 2": ["Terminal 2", "Terminal 2"],
  "Терминал 3": ["Terminal 3", "Terminal 3"],
  "Рабочий стол 1": ["Workstation 1", "Estação 1"],
  "Рабочий стол 2": ["Workstation 2", "Estação 2"],
  "Пульт отдела 4": ["Desk (Bay 4)", "Mesa (Setor 4)"],
  "Пульт отдела 6": ["Desk (Bay 6)", "Mesa (Setor 6)"],
  "Пульт отдела 7": ["Desk (Bay 7)", "Mesa (Setor 7)"],
  "Пульт отдела 8": ["Desk (Bay 8)", "Mesa (Setor 8)"],
  "Пульт отдела 14": ["Desk (Bay 14)", "Mesa (Setor 14)"],
  "Пульт отдела 23": ["Desk (Bay 23)", "Mesa (Setor 23)"],
});

const ITEM_NAMES: Readonly<Record<string, string>> = {
  "pilot-seat": "Кресло пилота",
  "pilot-table": "Стол в пилотной",
  "berth-table": "Стол кают-компании",
  "terminal-1": "Терминал 1",
  "terminal-2": "Терминал 2",
  "terminal-3": "Терминал 3",
  "desk-02-1": "Рабочий стол 1",
  "desk-02-2": "Рабочий стол 2",
  "desk-04-1": "Пульт отдела 4",
  "desk-06-1": "Пульт отдела 6",
  "desk-07-1": "Пульт отдела 7",
  "desk-08-1": "Пульт отдела 8",
  "desk-14-1": "Пульт отдела 14",
  "desk-23-1": "Пульт отдела 23",
};

export function itemLabel(key: string, language: Language): string {
  const ru = ITEM_NAMES[key];
  return ru ? tr(ru, language) : key;
}

export function reasonMessage(reason: ValidationReason, language: Language): string {
  switch (reason) {
    case "bounds":
      return tr("Нельзя ставить за стеной или вне отсека.", language);
    case "obstacle":
      return tr("Место занято стеной или стационарным узлом.", language);
    case "door":
      return tr("Оставьте проход у двери свободным (0.8 м).", language);
    case "collision":
      return tr("Предмет пересекается с другим оборудованием.", language);
    default:
      return tr("Недопустимое положение предмета.", language);
  }
}

export function crewMark(id: string, names: Readonly<Record<string, string>>, language: Language): string {
  const name = names[id];
  const base = tr("Переставил экипаж", language);
  return name ? `${base}: ${name}` : base;
}
