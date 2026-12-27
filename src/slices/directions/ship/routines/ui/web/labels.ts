import type { WorldEvent } from "../../contract/world";
import type { Language } from "#locale";

// [en, ru, pt-BR]. Server keys are open-ended: an unknown key shows as itself
// instead of breaking the panel.
type Row = readonly [string, string, string];
const table: Record<string, Row> = {
  title: ["Crew life", "Жизнь экипажа", "Vida da tripulação"],
  clock: ["Ship time", "Время на корабле", "Hora da nave"],
  paused: ["Paused", "Пауза", "Pausado"],
  loading: ["Loading crew life…", "Загружаем жизнь экипажа…", "Carregando a vida da tripulação…"],
  furnitureN: ["furniture #{code}", "мебель №{code}", "móvel nº {code}"],
  muster: ["General muster", "Общий сбор", "Chamada geral"],
  musterRoom: ["Muster: {room}", "Сбор: {room}", "Chamada: {room}"],
  allClear: ["All clear", "Отбой", "Fim do alarme"],
  alarm: ["Evacuation: {rooms}", "Эвакуация: {rooms}", "Evacuação: {rooms}"],
  alarmSafe: ["safe room: {room}", "безопасный отсек: {room}", "compartimento seguro: {room}"],
  agentBlock: ["Character at work", "Характер в работе", "Personalidade no trabalho"],
  retry: ["Retry", "Повторить", "Tentar de novo"],
  failed: ["Could not load crew life", "Не удалось загрузить жизнь экипажа", "Não foi possível carregar a vida da tripulação"],
  actionFailed: ["The captain's order was not accepted", "Распоряжение не принято", "A ordem não foi aceita"],
  musterNowhere: ["Nowhere to evacuate to: there is no other compartment", "Некуда эвакуироваться: нет другого отсека", "Não há para onde evacuar: não há outro compartimento"],
  shipPaused: ["The ship is paused", "Корабль на паузе", "A nave está em pausa"],
  noAlarm: ["There is no alarm", "Тревоги нет", "Não há alarme"],
  captainOnly: ["Captain only", "Только капитан", "Só o capitão"],
  empty: ["Nobody is aboard yet.", "На борту пока никого нет.", "Ainda não há ninguém a bordo."],
  people: ["Crew", "Экипаж", "Tripulação"],
  items: ["Things aboard", "Вещи на борту", "Coisas a bordo"],
  journal: ["Journal", "Журнал", "Diário"],
  noEvents: ["Quiet so far.", "Пока тихо.", "Tudo calmo por enquanto."],
  aliveSwitch: ["Crew lives between tasks", "Экипаж живёт между задачами", "A tripulação vive entre as tarefas"],
  hold: ["Hold", "Задержать", "Reter"],
  release: ["Release", "Отпустить", "Liberar"],
  held: ["waits for the captain", "ждёт капитана", "aguarda o capitão"],
  with: ["With", "Вместе с", "Com"],
  work: ["Task", "Задача", "Tarefa"],
  lately: ["Lately", "Недавнее", "Há pouco"],
  place: ["Where and how", "Где и как", "Onde e como"],
  holding: ["In hands", "В руках", "Nas mãos"],
  nothing: ["nothing", "ничего", "nada"],
  room: ["Room", "Отсек", "Compartimento"],
  character: ["Character", "Характер", "Caráter"],
  noPerson: ["This member has not appeared aboard yet.", "Этот участник ещё не появился на борту.", "Este membro ainda não apareceu a bordo."],
  "trait.patience": ["Patience", "Терпение", "Paciência"],
  "trait.tidiness": ["Tidiness", "Аккуратность", "Organização"],
  "trait.sociability": ["Sociability", "Общительность", "Sociabilidade"],
  chronotype: ["Rhythm", "Ритм", "Ritmo"],
  drink: ["Drink", "Напиток", "Bebida"],
  habits: ["Habits", "Привычки", "Hábitos"],
  now: ["Now", "Сейчас", "Agora"],
  "chrono.early": ["early riser", "жаворонок", "madrugador"],
  "chrono.even": ["even", "ровный", "regular"],
  "chrono.late": ["night owl", "сова", "noturno"],
  "drink.tea": ["tea", "чай", "chá"],
  "drink.cocoa": ["cocoa", "какао", "cacau"],
  "drink.water": ["water", "вода", "água"],
  "habit.own-mug": ["own mug", "своя кружка", "caneca própria"],
  "habit.reads-at-table": ["reads at the table", "читает за столом", "lê à mesa"],
  "habit.tidies-others": ["tidies up after others", "убирает за другими", "arruma depois dos outros"],
  "habit.walks-after-meals": ["walks after meals", "гуляет после еды", "caminha depois de comer"],
  "habit.quiet-corner": ["prefers a quiet corner", "любит тихий угол", "prefere um canto quieto"],
  "habit.early-tea": ["morning tea", "утренний чай", "chá da manhã"],
  "habit.night-snack": ["night snacks", "ночные перекусы", "lanches noturnos"],
  "pose.stand": ["standing", "стоит", "em pé"],
  "pose.lean": ["leaning on the wall", "у стены", "apoiado na parede"],
  "pose.crouch": ["crouching", "на корточках", "agachado"],
  "pose.sit": ["sitting", "сидит", "sentado"],
  "pose.sit-floor": ["sitting on the floor", "сидит на полу", "sentado no chão"],
  "pose.lie": ["lying", "лежит", "deitado"],
  "pose.lie-floor": ["lying on the floor", "лежит на полу", "deitado no chão"],
  "step.go": ["walking", "идёт", "caminhando"],
  "step.take": ["taking", "берёт", "pegando"],
  "step.put": ["putting down", "кладёт", "colocando"],
  "step.give": ["handing over", "передаёт", "entregando"],
  "step.pose": ["changing pose", "меняет позу", "mudando de posição"],
  "step.move": ["moving furniture", "двигает мебель", "movendo móveis"],
  "kind.mug": ["mug", "кружка", "caneca"],
  "kind.plate": ["plate", "тарелка", "prato"],
  "kind.bowl": ["bowl", "миска", "tigela"],
  "kind.kettle": ["kettle", "чайник", "chaleira"],
  "kind.book": ["book", "книга", "livro"],
  "kind.tablet": ["tablet", "планшет", "tablet"],
  "kind.blanket": ["blanket", "плед", "cobertor"],
  "kind.toolkit": ["toolkit", "набор инструментов", "kit de ferramentas"],
  "kind.flask": ["flask", "фляга", "cantil"],
  "state.full": ["full", "полная", "cheio"],
  "state.dirty": ["dirty", "грязная", "sujo"],
  "event.joined": ["{who} came aboard", "Новичок на борту: {who}", "{who} embarcou"],
  "event.left": ["{who} left the ship", "На борту больше нет: {who}", "{who} deixou a nave"],
  "event.did": ["{who}: {text}", "{who}: {text}", "{who}: {text}"],
  "event.take": ["{who} took: {thing}", "{who} берёт: {thing}", "{who} pegou: {thing}"],
  "event.put": ["{who} put down: {thing}", "{who} кладёт: {thing}", "{who} deixou: {thing}"],
  "event.give": ["{who} gave {to}: {thing}", "{who} отдаёт ({to}): {thing}", "{who} entregou a {to}: {thing}"],
  "event.came": ["{who} came up to {to}", "{who} подходит: {to}", "{who} foi até {to}"],
  "event.moved": ["{who} moved the {furniture}", "{who} двигает: {furniture}", "{who} mudou: {furniture}"],
  "event.reverted": ["The captain put back the {furniture}", "Капитан вернул на место: {furniture}", "O capitão repôs: {furniture}"],
  putBack: ["Put back", "Вернуть на место", "Repor"],
  "event.built": ["{who} ordered a compartment: {room}", "{who} заказывает отсек: {room}", "{who} pediu um compartimento: {room}"],
  "event.evacuation.start": ["The captain called a general muster", "Капитан объявил общий сбор", "O capitão convocou a chamada geral"],
  "event.evacuation.over": ["All clear: everybody may return", "Отбой: можно возвращаться", "Fim do alarme: podem voltar"],
  biography: ["Biography & individuality", "Биография и индивидуальность", "Biografia e individualidade"],
  temperament: ["Temperament", "Склад характера", "Temperamento"],
  origin: ["Origin", "Происхождение", "Origem"],
  personalGoal: ["Personal goal", "Личная цель", "Objetivo pessoal"],
  style: ["Uniform style", "Стиль формы", "Estilo do uniforme"],
  personalMemory: ["Personal memory", "Личная память", "Memória pessoal"],
  noMemory: ["No notable memories yet.", "Значимых воспоминаний пока нет.", "Ainda não há memórias marcantes."],
  development: ["Development", "Развитие", "Desenvolvimento"],
  level: ["Level {n}", "Уровень {n}", "Nível {n}"],
  levelShort: ["Lv {n}", "Ур. {n}", "Nv {n}"],
  tier: ["Tier {n}", "Ступень {n}", "Faixa {n}"],
  acceptedTasks: ["Accepted tasks: {n}", "Принято задач: {n}", "Tarefas aceitas: {n}"],
  xpProgress: ["{xp} XP ({toNext} to next)", "{xp} XP (до след.: {toNext})", "{xp} XP (faltam {toNext})"],
  xpTotal: ["{xp} XP total", "Всего {xp} XP", "{xp} XP no total"],
  maxLevel: ["Maximum level", "Максимальный уровень", "Nível máximo"],
  lastContribution: ["Last contribution", "Последний вклад", "Última contribuição"],
  awardHistory: ["XP history ({n})", "История начислений ({n})", "Histórico de XP ({n})"],
  noAwards: ["No accepted results yet.", "Принятых результатов пока нет.", "Ainda não há resultados aceitos."],
  participants: ["Participants: {n}", "Участники: {n}", "Participantes: {n}"],
  cappedNote: ["capped by subgoal limit", "ограничено потолком подцели", "limitado pela meta"],
  "origin.orbital-dock": ["Orbital dock", "Орбитальный док", "Doca orbital"],
  "origin.relay-post": ["Relay post", "Релейный пост", "Posto de retransmissão"],
  "origin.cargo-run": ["Cargo run", "Грузовой рейс", "Rota de carga"],
  "origin.hydro-station": ["Hydro station", "Гидростанция", "Estação hídrica"],
  "origin.survey-cutter": ["Survey cutter", "Разведочный катер", "Cúter de pesquisa"],
  "origin.deep-telemetry": ["Deep telemetry post", "Пост дальней телеметрии", "Posto de telemetria"],
  "origin.foundry-ring": ["Foundry ring", "Литейное кольцо", "Anel de fundição"],
  "origin.colony-ferry": ["Colony ferry", "Колониальный паром", "Balsa colonial"],
  "motivation.map-quiet-routes": ["Map quiet routes", "Наносить тихие маршруты", "Mapear rotas calmas"],
  "motivation.keep-crew-steady": ["Keep the crew steady", "Поддерживать спокойствие экипажа", "Manter a tripulação firme"],
  "motivation.master-hull-craft": ["Master hull craft", "Совершенствовать ремесло корпуса", "Dominar o ofício do casco"],
  "motivation.preserve-ship-log": ["Preserve the ship log", "Беречь судовой журнал", "Preservar o diário da nave"],
  "motivation.build-reliable-watches": ["Build reliable watches", "Выстроить надёжные вахты", "Montar turnos confiáveis"],
  "motivation.bring-ark-safe": ["Bring the ark safe", "Довести ковчег в целости", "Levar a arca em segurança"],
  "motivation.mentor-newcomers": ["Mentor newcomers", "Помогать новичкам", "Apoiar novatos"],
  "motivation.refine-daily-order": ["Refine daily order", "Оттачивать повседневный порядок", "Aprimorar a ordem diária"],
  "temperament.steady": ["steady", "спокойный", "estável"],
  "temperament.methodical": ["methodical", "методичный", "metódico"],
  "temperament.warm": ["warm", "тёплый", "acolhedor"],
  "temperament.inquisitive": ["inquisitive", "любопытный", "curioso"],
  "temperament.vigilant": ["vigilant", "внимательный", "atento"],
  "temperament.pragmatic": ["pragmatic", "практичный", "pragmático"],
  "style.tailored": ["tailored", "строгий крой", "corte ajustado"],
  "style.field": ["field", "полевой", "de campo"],
  "style.minimal": ["minimal", "минималистичный", "minimalista"],
  "style.accent": ["accent", "акцентный", "com destaque"],
  "difficulty.routine": ["routine", "рутина", "rotina"],
  "difficulty.standard": ["standard", "стандарт", "padrão"],
  "difficulty.medium": ["medium", "средняя", "média"],
  "difficulty.high": ["high", "высокая", "alta"],
  "difficulty.milestone": ["subgoal milestone", "веха подцели", "marco da meta"],
  difficultyLevel: ["difficulty {n}/10", "сложность {n}/10", "complexidade {n}/10"],
  "reason.task_lead": ["lead", "автор результата", "responsável"],
  "reason.task_support": ["support", "помощь", "apoio"],
  "reason.task_coauthor": ["co-author", "соавтор", "coautor"],
  "reason.subgoal_completed": ["subgoal closed", "закрытие подцели", "meta concluída"],
  "memory.task_done": ["Accepted task: {title}", "Принята задача: {title}", "Tarefa aceita: {title}"],
  "memory.subgoal_done": ["Closed subgoal: {title}", "Закрыта подцель: {title}", "Meta concluída: {title}"],
  "memory.level_up": ["Reached level {level}", "Достигнут уровень {level}", "Alcançou o nível {level}"],
  "memory.friends": ["Became friends with {with}", "Новая дружба · {with}", "Ficou amigo(a) de {with}"],
  "memory.cooled": ["Grew apart from {with}", "Охлаждение в общении · {with}", "Se afastou de {with}"],
  "memory.helped": ["Helped {with}", "Помощь коллеге · {with}", "Ajudou {with}"],
  "memory.was_helped": ["Received help from {with}", "Поддержка от коллеги · {with}", "Recebeu ajuda de {with}"],
  "memory.rearranged": ["Rearranged ship furniture", "Перестановка мебели на борту", "Reorganizou móveis a bordo"],
  "memory.evacuated": ["Reached safety during evacuation", "Переход в безопасный отсек при эвакуации", "Chegou em segurança na evacuação"],
};
const index: Record<Language, 0 | 1 | 2> = { en: 0, ru: 1, "pt-BR": 2 };

export function fill(text: string, params: Record<string, string | number> = {}) {
  return text.replace(/\{(\w+)\}/g, (whole, key: string) => (key in params ? String(params[key]) : whole));
}
export function say(language: Language, key: string, params?: Record<string, string | number>) {
  const row = table[key];
  return row ? fill(row[index[language]], params) : key;
}
/** A word of a group (pose, step, thing kind); unknown keys stay readable. */
export function word(language: Language, group: string, value: string) {
  const key = `${group}.${value}`;
  return table[key] ? say(language, key) : value;
}
export type Names = { person: (id: string) => string; thing: (id: string) => string };
export function eventText(language: Language, event: WorldEvent, names: Names) {
  const key = `event.${event.key}`;
  if (!table[key]) return event.key;
  const p = event.params ?? {};
  return say(language, key, {
    who: event.who ? names.person(event.who) : "",
    to: typeof p.to === "string" ? names.person(p.to) : "",
    thing: typeof p.thing === "string" ? word(language, "kind", p.thing) : "",
    furniture: typeof p.code === "number" ? furnitureName(language, p.code) : "",
    room: typeof p.room === "number" ? roomName(language, p.room) : "",
    text: event.text ?? "",
  });
}
export const eventKeys = Object.keys(table).filter((k) => k.startsWith("event.")).map((k) => k.slice(6));

const rooms: Record<number, Row> = {
  1: ["Pilot cabin", "Пилотная кабина", "Cabine de pilotagem"],
  2: ["Navigation", "Навигация", "Navegação"],
  4: ["Analytics Department", "Аналитический отдел", "Departamento de Análise"],
  5: ["Trading Post", "Торговый пост", "Posto de Comércio"],
  6: ["Risk Control Post", "Пост контроля риска", "Posto de Controle de Riscos"],
  7: ["Radio Room", "Радиорубка", "Sala de Rádio"],
  8: ["Recon Dome", "Купол разведки", "Cúpula de Reconhecimento"],
  10: ["Living Quarters", "Жилой блок", "Bloco Residencial"],
  11: ["Galley", "Камбуз", "Cozinha"],
  12: ["Mess Hall", "Кают-компания", "Refeitório"],
  14: ["Biolab", "Биолаборатория", "Biolaboratório"],
  23: ["Workshop", "Мастерская", "Oficina"],
  25: ["Crew Quarters", "Каюты экипажа", "Cabines da Tripulação"],
};
const furniture: Record<number, Row> = {
  1: ["pilot seat", "кресло пилота", "assento do piloto"],
  2: ["pilot table", "стол в рубке", "mesa da cabine"],
  3: ["berth table", "стол в жилом блоке", "mesa do alojamento"],
  4: ["trading terminal 1", "торговый терминал 1", "terminal de comércio 1"],
  5: ["trading terminal 2", "торговый терминал 2", "terminal de comércio 2"],
  6: ["trading terminal 3", "торговый терминал 3", "terminal de comércio 3"],
  7: ["navigation desk 1", "стол в навигации 1", "mesa de navegação 1"],
  8: ["navigation desk 2", "стол в навигации 2", "mesa de navegação 2"],
  9: ["analytics desk", "стол аналитиков", "mesa da análise"],
  10: ["risk control desk", "стол контроля риска", "mesa de controle de riscos"],
  11: ["radio desk", "стол в радиорубке", "mesa da sala de rádio"],
  12: ["recon dome desk", "стол в куполе разведки", "mesa da cúpula"],
  13: ["biolab desk", "стол в биолаборатории", "mesa do biolaboratório"],
  14: ["workshop desk", "стол в мастерской", "mesa da oficina"],
};
/** Name of a furniture group by its decor code; unknown codes stay readable. */
export function furnitureName(language: Language, code: number) {
  const row = furniture[code];
  return row ? row[index[language]] : fill(say(language, "furnitureN"), { code });
}
export function roomName(language: Language, room: number) {
  const row = rooms[room];
  return row ? row[index[language]] : `${say(language, "room")} ${room}`;
}
export function shipClock(seconds: number) {
  const minutes = Math.floor((7 * 60 + seconds / 60) % (24 * 60));
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
}
