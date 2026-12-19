import type { LifeEvent } from "@contract";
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
  relations: ["Relations", "Отношения", "Relações"],
  agentBlock: ["In the agent's work instructions (last, tone only)", "В рабочих инструкциях агента (последним, только тон)", "Nas instruções de trabalho do agente (por último, só o tom)"],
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
  goods: ["Shared stores", "Общие запасы", "Estoques comuns"],
  journal: ["Journal", "Журнал", "Diário"],
  noEvents: ["Quiet so far.", "Пока тихо.", "Tudo calmo por enquanto."],
  initiatives: ["Rearrangements by the crew", "Перестановки экипажа", "Mudanças feitas pela tripulação"],
  noInitiatives: ["The crew has not moved anything.", "Экипаж ничего не переставлял.", "A tripulação não mudou nada."],
  initiativeSwitch: ["Crew may rearrange furniture", "Экипаж может переставлять мебель", "A tripulação pode mudar os móveis"],
  revert: ["Revert", "Вернуть", "Desfazer"],
  reverted: ["Reverted", "Возвращено", "Desfeito"],
  done: ["Done", "Выполнено", "Feito"],
  hold: ["Hold", "Задержать", "Reter"],
  release: ["Release", "Отпустить", "Liberar"],
  social: ["Meeting place", "Место общения", "Ponto de encontro"],
  noSocial: ["Not chosen yet", "Пока не выбрано", "Ainda não escolhido"],
  holding: ["In hands", "В руках", "Nas mãos"],
  nothing: ["nothing", "ничего", "nada"],
  room: ["Room", "Отсек", "Compartimento"],
  shared: ["shared", "общая", "comum"],
  ownedBy: ["of {name}", "{name}", "de {name}"],
  at: ["location: {place}", "где: {place}", "local: {place}"],
  carriedBy: ["carried by {name}", "несёт {name}", "levado por {name}"],
  gain: ["saves about {n} m a day", "экономит около {n} м в сутки", "economiza cerca de {n} m por dia"],
  gainSocial: ["more seats to meet", "больше мест для встреч", "mais lugares para encontros"],
  by: ["by {name}", "{name}", "por {name}"],
  character: ["Character", "Характер", "Caráter"],
  noPerson: ["This member has not appeared aboard yet.", "Этот участник ещё не появился на борту.", "Este membro ainda não apareceu a bordo."],
  "trait.patience": ["Patience", "Терпение", "Paciência"],
  "trait.tidiness": ["Tidiness", "Аккуратность", "Organização"],
  "trait.sociability": ["Sociability", "Общительность", "Sociabilidade"],
  "need.energy": ["Energy", "Бодрость", "Energia"],
  "need.nourishment": ["Fed", "Сытость", "Saciedade"],
  "need.social": ["Company", "Общение", "Companhia"],
  "need.comfort": ["Comfort", "Уют", "Conforto"],
  chronotype: ["Rhythm", "Ритм", "Ritmo"],
  drink: ["Drink", "Напиток", "Bebida"],
  habits: ["Habits", "Привычки", "Hábitos"],
  now: ["Now", "Сейчас", "Agora"],
  "goods.tea": ["Tea", "Чай", "Chá"],
  "goods.cocoa": ["Cocoa", "Какао", "Cacau"],
  "goods.rations": ["Rations", "Пайки", "Rações"],
  "goods.reserve": ["Hold reserve", "Запас трюма", "Reserva do porão"],
  "goods.order": ["Order", "Порядок", "Ordem"],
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
  "activity.sleep": ["Sleeping", "Спит", "Dormindo"],
  "activity.eat": ["Eating", "Ест", "Comendo"],
  "activity.drink": ["Having a drink", "Пьёт", "Bebendo"],
  "activity.wash": ["Washing up", "Моет посуду", "Lavando a louça"],
  "activity.tidy": ["Tidying", "Наводит порядок", "Arrumando"],
  "activity.read": ["Reading", "Читает", "Lendo"],
  "activity.chat": ["Chatting", "Беседует", "Conversando"],
  "activity.rest": ["Resting", "Отдыхает", "Descansando"],
  "activity.walk": ["Strolling", "Прогуливается", "Passeando"],
  "activity.work": ["At work", "Работает", "Trabalhando"],
  "activity.rearrange": ["Rearranging", "Переставляет мебель", "Mudando os móveis"],
  "activity.wait": ["Waiting", "Ждёт", "Esperando"],
  "activity.hold": ["On the captain's hold", "Ждёт приказа капитана", "Aguardando o capitão"],
  "activity.help": ["Helping a friend", "Помогает другу", "Ajudando um amigo"],
  "activity.evacuate": ["Evacuating", "Эвакуируется", "Evacuando"],
  "step.give": ["handing over", "передаёт", "entregando"],
  "step.go": ["walking", "идёт", "caminhando"],
  "step.pick": ["picking up", "берёт", "pegando"],
  "step.fill": ["filling", "наливает", "enchendo"],
  "step.use": ["using", "занят", "usando"],
  "step.put": ["putting down", "ставит", "colocando"],
  "step.wash": ["washing", "моет", "lavando"],
  "step.wait": ["waiting", "ждёт", "esperando"],
  "step.move-furniture": ["moving furniture", "двигает мебель", "movendo móveis"],
  "motive.arrived": ["has just come aboard", "только что поднялся на борт", "acabou de embarcar"],
  "motive.hold": ["the captain asked to wait", "капитан попросил подождать", "o capitão pediu para esperar"],
  "motive.away": ["not aboard right now", "сейчас не на борту", "não está a bordo agora"],
  "motive.idle": ["nothing to do right now", "пока нечем заняться", "sem nada para fazer agora"],
  "motive.queue": ["somebody is at the sink or stove", "у раковины или плиты занято", "a pia ou o fogão está ocupado"],
  "motive.nowhere": ["no free place to put it down", "негде поставить", "sem lugar livre para colocar"],
  "motive.help_drink": ["a friend is worn out: bringing a drink", "другу нужны силы: несёт напиток", "um amigo está exausto: levando uma bebida"],
  "motive.help_food": ["a friend is hungry: bringing a dish", "друг голоден: несёт еду", "um amigo está com fome: levando comida"],
  "motive.help_dishes": ["washing up after a friend", "моет посуду за другом", "lavando a louça de um amigo"],
  "motive.evacuate": ["leaving the room under evacuation", "уходит из эвакуируемого отсека", "saindo do compartimento evacuado"],
  "motive.task": ["a task came in", "пришла рабочая задача", "chegou uma tarefa"],
  "motive.tired": ["worn out", "нужен отдых", "precisa descansar"],
  "motive.night": ["night on the ship", "корабельная ночь", "noite na nave"],
  "motive.invited": ["was invited to talk", "позвали поговорить", "foi chamado para conversar"],
  "motive.route": ["the walk with things is too long", "слишком длинный путь с вещами", "o caminho com as coisas é longo demais"],
  "motive.social": ["nowhere good to meet", "негде нормально встретиться", "sem bom lugar para se encontrar"],
  "motive.hungry": ["hungry", "проголодался", "com fome"],
  "motive.meal": ["mealtime", "время еды", "hora da refeição"],
  "motive.mug_busy": ["own mug is in use", "своя кружка занята", "a própria caneca está em uso"],
  "motive.morning": ["morning drink", "утренний напиток", "bebida da manhã"],
  "motive.thirsty": ["wants a drink", "захотелось пить", "com sede"],
  "motive.read": ["wants to read", "захотелось почитать", "quer ler"],
  "motive.tidy": ["things were left out", "остались чужие вещи", "ficaram coisas fora do lugar"],
  "motive.finish": ["finishing what was started", "заканчивает начатое", "terminando o que começou"],
  "motive.lonely": ["wants company", "захотелось поговорить", "quer companhia"],
  "motive.rest": ["a short rest", "короткий отдых", "um descanso curto"],
  "motive.walk": ["a walk after the meal", "прогулка после еды", "caminhada depois da refeição"],
  "kind.mug": ["mug", "кружка", "caneca"],
  "kind.plate": ["plate", "тарелка", "prato"],
  "kind.bowl": ["bowl", "миска", "tigela"],
  "kind.kettle": ["kettle", "чайник", "chaleira"],
  "kind.book": ["book", "книга", "livro"],
  "kind.tablet": ["tablet", "планшет", "tablet"],
  "kind.blanket": ["blanket", "плед", "cobertor"],
  "kind.toolkit": ["toolkit", "набор инструментов", "kit de ferramentas"],
  "kind.flask": ["flask", "фляга", "cantil"],
  "state.clean": ["clean", "чистая", "limpo"],
  "state.full": ["full", "полная", "cheio"],
  "state.dirty": ["dirty", "грязная", "sujo"],
  "state.in-use": ["in use", "используется", "em uso"],
  "surface.shelf": ["shelf", "полка", "prateleira"],
  "surface.counter": ["counter", "стойка", "bancada"],
  "surface.sink": ["sink", "раковина", "pia"],
  "surface.stove": ["stove", "плита", "fogão"],
  "surface.table": ["table", "стол", "mesa"],
  "surface.desk": ["desk", "рабочий стол", "mesa de trabalho"],
  "surface.bunk": ["bunk", "койка", "beliche"],
  "surface.locker": ["locker", "шкафчик", "armário"],
  "event.item.washed": ["{who} washed the {item}", "{who} помыл(а): {item}", "{who} lavou: {item}"],
  "event.item.left": ["{who} left the {item} out", "{who} оставил(а) на месте: {item}", "{who} deixou fora do lugar: {item}"],
  "event.tidy.done": ["{who} put the {item} back", "{who} вернул(а) на место: {item}", "{who} guardou: {item}"],
  "event.chat.missed": ["{who} waited, but nobody came", "{who} ждал(а), но никто не пришёл", "{who} esperou, mas ninguém veio"],
  "event.wait.gaveup": ["{who} got tired of waiting at the {surface}", "{who} устал(а) ждать: {surface}", "{who} cansou de esperar: {surface}"],
  "event.goods.empty": ["{goods} has run out, so it is water instead", "Закончилось: {goods}, пьём воду", "Acabou: {goods}, só água"],
  "event.goods.restocked": ["Hold restock: tea {tea}, cocoa {cocoa}, rations {rations}, reserve {reserve}", "Пополнение из трюма: чай {tea}, какао {cocoa}, пайки {rations}, запас {reserve}", "Reposição do porão: chá {tea}, cacau {cocoa}, rações {rations}, reserva {reserve}"],
  "event.life.migrated": ["The ship was refitted: {items} things were laid back in place", "Корабль переоборудован: вещи на новых местах ({items})", "A nave foi reformada: coisas guardadas em novos lugares ({items})"],
  "event.eat.basic": ["{who} made do with a basic ration", "{who} обошёл(ла)сь базовым пайком", "{who} se virou com a ração básica"],
  "event.work.interrupt": ["{who} left everyday things for a task", "{who} отложил(а) быт ради задачи", "{who} deixou o dia a dia por uma tarefa"],
  "event.social.set": ["{who} suggested a meeting place: {surface}", "{who} предложил(а) место общения: {surface}", "{who} sugeriu um ponto de encontro: {surface}"],
  "event.rearrange.done": ["{who} moved the {furniture} (saves ≈{gain} m)", "{who} переставил(а): {furniture} (выгода ≈{gain} м)", "{who} mudou: {furniture} (ganho ≈{gain} m)"],
  "event.rearrange.blocked": ["{who} could not move the {furniture}", "{who} не смог(ла) переставить: {furniture}", "{who} não conseguiu mudar: {furniture}"],
  "event.rearrange.reverted": ["The captain put the {furniture} back", "Капитан вернул на место: {furniture}", "O capitão devolveu ao lugar: {furniture}"],
  "event.help.drink": ["{who} brought {with} a drink", "{who} принёс(ла) напиток: {with}", "{who} levou uma bebida a {with}"],
  "event.help.food": ["{who} brought {with} something to eat", "{who} принёс(ла) еду: {with}", "{who} levou comida a {with}"],
  "event.help.dishes": ["{who} washed up after {with}", "{who} помыл(а) посуду за {with}", "{who} lavou a louça de {with}"],
  "event.relation.friends": ["{who} and {with} became friends", "{who} и {with} подружились", "{who} e {with} ficaram amigos"],
  "event.relation.cooled": ["{who} and {with} have grown apart", "{who} и {with} охладели друг к другу", "{who} e {with} se afastaram"],
  "event.evacuation.start": ["Evacuation: rooms {rooms}", "Эвакуация: отсеки {rooms}", "Evacuação: compartimentos {rooms}"],
  "event.evacuation.safe": ["{who} reached a safe room", "{who} добрался(лась) до безопасного отсека", "{who} chegou a um compartimento seguro"],
  "event.evacuation.over": ["All clear: everybody may return", "Отбой: можно возвращаться", "Fim do alarme: podem voltar"],
  "event.work.break": ["{who} stepped away from the task to eat or rest", "{who} отошёл(ла) от задачи поесть или отдохнуть", "{who} saiu da tarefa para comer ou descansar"],
  "event.work.resume": ["{who} is back at the task", "{who} вернулся (вернулась) к задаче", "{who} voltou à tarefa"],
  "event.work.woken": ["{who} was woken for a task", "{who} разбудили ради задачи", "{who} foi acordado para uma tarefa"],
  "event.chat.line.0": ["{who}: “Is it always this quiet at night, {with}?”", "{who}: «Тут по ночам всегда так тихо, {with}?»", "{who}: “Aqui é sempre tão quieto à noite, {with}?”"],
  "event.chat.line.1": ["{who}: “{with}, did you try today's tea?”", "{who}: «{with}, ты пробовал(а) сегодняшний чай?»", "{who}: “{with}, você provou o chá de hoje?”"],
  "event.chat.line.2": ["{who}: “The stars look closer from the pilot cabin, {with}.”", "{who}: «Из пилотной кабины звёзды ближе, {with}».", "{who}: “As estrelas parecem mais perto da cabine, {with}.”"],
  "event.chat.line.3": ["{who}: “Who keeps taking my mug, {with}?”", "{who}: «{with}, кто всё время берёт мою кружку?»", "{who}: “{with}, quem fica pegando minha caneca?”"],
  "event.chat.line.4": ["{who}: “Good thing the stores are still full, {with}.”", "{who}: «Хорошо, что запасы ещё не пусты, {with}».", "{who}: “Que bom que os estoques ainda estão cheios, {with}.”"],
  "event.chat.line.5": ["{who}: “Shall we rest a little, {with}?”", "{who}: «{with}, давай немного отдохнём?»", "{who}: “{with}, vamos descansar um pouco?”"],
  "event.chat.line.6": ["{who}: “It's nice here, {with}. Almost like home.”", "{who}: «Тут уютно, {with}. Почти как дома».", "{who}: “Aqui é agradável, {with}. Quase como em casa.”"],
  "event.chat.line.8": ["{who}: “Good morning, {with}. Did you sleep well?”", "{who}: «Доброе утро, {with}. Хорошо спалось?»", "{who}: “Bom dia, {with}. Dormiu bem?”"],
  "event.chat.line.9": ["{who}: “Can't sleep either, {with}?”", "{who}: «{with}, тебе тоже не спится?»", "{who}: “{with}, você também está sem sono?”"],
  "event.chat.line.7": ["{who}: “Don't forget the dishes, {with}!”", "{who}: «{with}, не забудь про посуду!»", "{who}: “{with}, não esqueça a louça!”"],
};
const index: Record<Language, 0 | 1 | 2> = { en: 0, ru: 1, "pt-BR": 2 };

export function fill(text: string, params: Record<string, string | number> = {}) {
  return text.replace(/\{(\w+)\}/g, (whole, key: string) => (key in params ? String(params[key]) : whole));
}
export function say(language: Language, key: string, params?: Record<string, string | number>) {
  const row = table[key];
  return row ? fill(row[index[language]], params) : key;
}
/** Message key of an activity, step, motive, item kind or state; unknown keys stay readable. */
export function word(language: Language, group: string, value: string) {
  const key = `${group}.${value}`;
  return table[key] ? say(language, key) : value;
}
export function motiveText(language: Language, key: string) {
  return table[key] ? say(language, key) : key.replace(/^motive\./, "");
}
export type Names = { person: (id: string) => string; item: (id: string) => string; surface: (id: string) => string };
export function eventText(language: Language, event: LifeEvent, names: Names) {
  const p = event.params ?? {};
  const base: Record<string, string | number> = {
    who: event.who ? names.person(event.who) : "",
    item: event.item ? names.item(event.item) : "",
  };
  const key = event.key === "chat.line" ? `event.chat.line.${Number(p.topic ?? 0)}` : `event.${event.key}`;
  if (!table[key]) return event.key;
  const extra: Record<string, string | number> = { ...p };
  if (typeof p.with === "string") extra.with = names.person(p.with);
  if (typeof p.surface === "string") extra.surface = names.surface(p.surface);
  if (typeof p.code === "number") extra.furniture = furnitureName(language, p.code);
  if (typeof p.goods === "string") extra.goods = word(language, "goods", p.goods);
  return say(language, key, { ...extra, ...base });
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
  const minutes = Math.floor((7 * 60 + (seconds * 6) / 60) % (24 * 60));
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
}
