import type { Language } from "#locale";
import type { Role } from "./rhythm";

const roles: Record<Role | "captain", string> = {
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
  return roles[id as Role];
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

const states: Record<string, readonly [string, string]> = {
  "На совещании": ["In a meeting", "Em reunião"],
  "Идёт на совещание": ["Joining the meeting", "Indo à reunião"],
  "Обходит корабль": ["Patrolling the ship", "Em ronda na nave"],
  "Следит за курсом": ["Monitoring the course", "Monitorando a rota"],
  "Чинит палубный люк": ["Repairing the hatch", "Consertando a escotilha"],
  "Сверяет сводки": ["Reviewing reports", "Conferindo relatórios"],
  "Готовит обед": ["Preparing lunch", "Preparando o almoço"],
  "Проверяет растения": ["Checking the plants", "Cuidando das plantas"],
  "Настраивает реактор": ["Adjusting the reactor", "Ajustando o reator"],
  Завтракает: ["Having breakfast", "Tomando café da manhã"],
  Обедает: ["Having lunch", "Almoçando"],
  Ужинает: ["Having dinner", "Jantando"],
  "Пьёт чай": ["Drinking tea", "Tomando chá"],
  "Спит на мате": ["Sleeping on a mat", "Dormindo no colchonete"],
  "Спит на койке": ["Sleeping in a bunk", "Dormindo no beliche"],
  "Смотрит на карту": ["Studying the map", "Consultando o mapa"],
  "Смотрит в иллюминатор": ["Looking out into space", "Observando o espaço"],
  Читает: ["Reading", "Lendo"],
  Отдыхает: ["Resting", "Descansando"],
  Встаёт: ["Getting up", "Levantando"],
  "Освобождает проход": ["Clearing the aisle", "Liberando a passagem"],
  "Пропускает коллегу": ["Letting a crewmate pass", "Dando passagem"],
  "Ждёт у прохода": ["Waiting by the door", "Aguardando na entrada"],
  "На совете командиров": ["At the command council", "No conselho de comando"],
  "Работает на посту": ["Working at a station", "Trabalhando no posto"],
  "Работает за столом": ["Working at a desk", "Trabalhando à mesa"],
  "Работает с планшетом": ["Using a tablet", "Usando o tablet"],
  "Готовит чай": ["Making tea", "Preparando chá"],
  "У шлюза": ["At the airlock", "Na eclusa"],
  "Ждёт приказа": ["Waiting for orders", "Aguardando ordens"],
  "В кресле пилота": ["In the pilot seat", "No assento de pilotagem"],
  "Сидит за столом · пьёт чай": ["Having tea at the table", "Tomando chá à mesa"],
  "Отдыхает на диване": ["Resting on the sofa", "Descansando no sofá"],
  "Сидит за столом": ["Seated at the table", "À mesa"],
  "Идёт на совет": ["Going to the council", "Indo ao conselho"],
  Садится: ["Sitting down", "Sentando"],
  "Идёт к месту": ["Going to a seat", "Indo ao assento"],
  "Идёт к шлюзу": ["Going to the airlock", "Indo à eclusa"],
  "Возвращается на пост": ["Returning to the station", "Voltando ao posto"],
  "Следует к месту": ["On the way", "A caminho"],
  "Укладывается спать": ["Lying down", "Deitando"],
  "Идёт пить чай": ["Going for tea", "Indo tomar chá"],
  "Идёт к столу": ["Going to the table", "Indo à mesa"],
  "Идёт отдыхать": ["Going to rest", "Indo descansar"],
  "Гуляет по кораблю": ["Walking around the ship", "Caminhando pela nave"],
};

export function roomName(id: number, language: Language) {
  return (rooms[id] ?? rooms[0])[language === "ru" ? 0 : language === "en" ? 1 : 2];
}

export function actionName(value: string, language: Language) {
  if (language === "ru") return value;
  return (states[value] ?? states["Отдыхает"]!)[language === "en" ? 0 : 1];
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
