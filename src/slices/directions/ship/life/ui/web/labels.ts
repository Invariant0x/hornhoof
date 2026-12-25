import type { Language } from "#locale";
const roles: Record<string, string> = {
  mira: "Mira",
  tech: "Lev",
  diner: "Lina",
  cook: "Yan",
  botanist: "Eli",
  engineer: "Damir",
  captain: "Captain",
};
export function personName(id: string, original: string, language: Language) {
  if (id === "captain")
    return language === "pt-BR" ? "Capitão" : language === "ru" ? "Капитан" : "Captain";
  if (language === "ru" || !Object.hasOwn(roles, id)) return original;
  return roles[id]!;
}

// Resolve by stable room id on each report. Room names supplied in an
// earlier layout may already have been translated for a different UI locale.
const rooms = [
  ["Переход", "Passage", "Corredor"],
  ["Пилотная кабина", "Pilot cabin", "Cabine de pilotagem"],
  ["Навигация", "Navigation", "Navegação"],
  ["Совет командиров", "Commanders' Council", "Conselho de Comandantes"],
  ["Аналитический отдел", "Analytics Department", "Departamento de Análise"],
  ["Торговый пост", "Trading Post", "Posto de Comércio"],
  ["Пост контроля риска", "Risk Control Post", "Posto de Controle de Riscos"],
  ["Радиорубка", "Radio Room", "Sala de Rádio"],
  ["Купол разведки", "Recon Dome", "Cúpula de Reconhecimento"],
  ["Вычислительный отсек", "Compute Bay", "Compartimento de Computação"],
  ["Жилой блок", "Living Quarters", "Bloco Residencial"],
  ["Камбуз", "Galley", "Cozinha"],
  ["Кают-компания", "Mess Hall", "Refeitório"],
  ["Оранжерея", "Greenhouse", "Estufa"],
  ["Биолаборатория", "Biolab", "Biolaboratório"],
  ["Медблок", "Medbay", "Enfermaria"],
  ["Криогалерея", "Cryo Gallery", "Galeria Criogênica"],
  ["Машинное отделение", "Engine Room", "Sala de Máquinas"],
  ["Энергоблок", "Power Unit", "Bloco de Energia"],
  ["Мастерская", "Workshop", "Oficina"],
  ["Склад", "Storage", "Depósito"],
  ["Кладовая с холодильником", "Cold Storage", "Despensa Refrigerada"],
  ["Наружный шлюз", "Outer Airlock", "Eclusa Externa"],
  ["Стыковочный док", "Docking Bay", "Doca de Acoplagem"],
  ["Транзитная галерея", "Transit Gallery", "Galeria de Trânsito"],
  ["Каюты экипажа", "Crew Quarters", "Cabines da Tripulação"],
  ["Обзорная палуба", "Observation Deck", "Deck de Observação"],
] as const;

export function roomName(id: number, language: Language) {
  return (rooms[id] ?? rooms[0])[language === "ru" ? 0 : language === "en" ? 1 : 2];
}

export const rosterText = {
  en: { title: "Crew", shift: "Crew watch", working: "On duty", empty: "This room is empty.", levelShort: "Lv" },
  ru: {
    title: "Экипаж",
    shift: "Смена экипажа",
    working: "На постах",
    empty: "В этом отсеке пока никого нет.",
    levelShort: "Ур.",
  },
  "pt-BR": {
    title: "Tripulação",
    shift: "Turno da tripulação",
    working: "Em serviço",
    empty: "Não há ninguém neste compartimento.",
    levelShort: "Nv",
  },
};
