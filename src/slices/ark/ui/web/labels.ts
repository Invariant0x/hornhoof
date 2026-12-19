import type { Copy, Language } from "#locale";
import type { JourneyLogEntry } from "./client";

const en = {
  title: "Ark & Cryo-Archive",
  subtitle:
    "Lead the protected cryo-archive to the game-defined landing site while accounting for every active crew member and sleeping colonist.",
  refresh: "Refresh",
  retry: "Retry",
  loading: "Loading ark telemetry…",
  loadFailed: "Could not load ark telemetry. Check the connection and try again.",
  pausedNotice: "Flight is paused. Distance, awakening, and landing commands are held until Play resumes.",
  readOnlyNotice: "Only the ship owner can awaken colonists or confirm landing.",

  phaseInTransit: "In transit",
  phaseApproachReady: "Approach ready",
  phaseLanded: "Landed",

  coreBadge: "Protected core 01",
  coreCardTitle: "Protected Ark Core",
  coreModuleLabel: "Module 01 · Pilot Cabin & Cryo Core",
  coreImmutable: "Non-detachable · Protected",
  coreCryoBuilt: "Cryo Gallery (16) connected",
  coreCryoNotBuilt: "Core archive active (Cryo Gallery 16 not yet built)",
  coreProtectionNote:
    "Core module 01 cannot be detached in the shipyard; it anchors the ark and its sleeping cryo pods.",

  countSleeping: "Sleeping in cryo",
  countAwake: "Active on board",
  countTotalLiving: "Total living",
  berthsSummary: "Berths: {occupied} / {capacity} occupied ({available} free)",
  berthsFullHint:
    "All berths are occupied. Build Living Quarters (10) or Crew Quarters (25) in Shipyard before awakening another sleeper.",
  invariantHint: "Awakening moves one colonist from cryo to active duty without changing the total living count.",

  voyageTitle: "Game-Defined Landing Course",
  destinationBadge: "Defined by game",
  coveredLabel: "Distance covered",
  remainingLabel: "Remaining to target",
  flightTimeLabel: "Active flight time",
  nearestLabel: "Nearest waypoint",
  finalSiteLabel: "Final landing site",
  kmUnit: "km",
  reachedBadge: "Reached",
  upcomingBadge: "Ahead",
  destinationMarker: "Landing site",

  tabArchive: "Crew & Cryo-Archive",
  tabLanding: "Landing & Rescued",
  tabHistory: "Journey History",

  activeSectionTitle: "Active Crew on Board",
  archiveSectionTitle: "Cryo-Archive Pods",
  noActiveCrew: "No active crew members registered yet.",
  kindCaptain: "Captain",
  kindHuman: "Crew",
  kindAgent: "Agent",
  kindAwakened: "Awakened",

  filterAll: "All pods",
  filterSleeping: "Sleeping",
  filterAwake: "Awakened",
  podLabel: "Pod",
  statusSleeping: "Sleeping",
  statusAwake: "Awake",
  wokeAtLabel: "Awakened at {km} km",
  awakenButton: "Awaken",
  awakeningBusy: "Waking…",
  confirmTitle: "Confirm Awakening · {name} ({pod})",
  confirmBody:
    "{name} ({role}) will leave pod {pod} at level 1 and take 1 free berth ({nextOccupied} / {capacity}). Living total stays {total}.",
  confirmAction: "Confirm awakening",
  cancelAction: "Cancel",
  awakenedFeedback: "{name} awakened from {pod}. Living total unchanged ({total}).",

  landingPendingTitle: "Landing Site Ahead",
  landingPendingBody:
    "Continue active flight until the ark reaches {destination}. {remaining} km remain before final approach.",
  landingReadyTitle: "Orbital Approach Ready",
  landingReadyBody:
    "The ark has reached {destination} ({distance} km). Confirm touchdown to record every rescued person and the voyage archive.",
  landingNoteLabel: "Captain’s landing note (optional)",
  landingNotePlaceholder: "Record touchdown coordinates or remarks for the landing manifest…",
  landButton: "Confirm landing",
  landingBusy: "Landing…",
  landedBannerTitle: "Touchdown Confirmed",
  landedBannerMeta: "Site: {destination} · Logged by {actor} · {distance} km · {duration}",
  landedRescuedTotal: "Rescued total",
  landedAwakeCount: "Active at landing",
  landedCryoCount: "Delivered in cryo",
  landedNoteLabel: "Captain’s note",
  rescuedManifestTitle: "Rescued People Manifest",

  historyEmpty: "No journey records yet.",
  historyAtKm: "{km} km",

  waypoints: {
    "cinder-relay": "Cinder Relay",
    "vesper-well": "Vesper Well",
    "aurora-shelf": "Aurora Shelf",
    "new-horizon-basin": "New Horizon Basin",
  } as Record<string, string>,

  roles: {
    "cryo-steward": "Cryo Steward",
    "hull-technician": "Hull Technician",
    botanist: "Botanist",
    medic: "Medic",
    engineer: "Engineer",
    navigator: "Navigator",
    chemist: "Chemist",
    geologist: "Geologist",
    hydroponist: "Hydroponist",
    architect: "Habitat Architect",
    "comms-tech": "Comms Specialist",
    surveyor: "Surface Surveyor",
  } as Record<string, string>,

  errors: {
    no_free_berth: "No free berth available. Build Living Quarters (10) or Crew Quarters (25) first.",
    confirmation_required: "Explicit captain confirmation with the matching pod code is required.",
    duplicate_request: "This awakening request was already processed.",
    target_not_reached: "Landing is unavailable until the ark reaches the game-defined landing site.",
    already_landed: "The ark has already landed and sealed its rescued manifest.",
    already_awake: "This colonist is already awake.",
    pod_not_found: "That cryo pod was not found in the archive.",
    paused: "Ark commands are blocked while the ship is paused.",
    owner_required: "Only the ship owner can issue ark commands.",
    unauthorized: "Sign in to manage the ark.",
    revision_conflict: "Ark state changed in another session. Telemetry was refreshed — try again.",
    note_too_long: "Landing note exceeds the 240-character limit.",
    storage_quota: "Not enough storage space to save ark state.",
    storage_error: "Failed to save ark state on the server.",
    generic: "Ark command failed. Refresh and try again.",
  } as Record<string, string>,

  logTemplates: {
    voyageStarted: "Ark departed for {destination}: {awake} active, {sleeping} sleeping ({total} total living).",
    awakened: "{name} ({pod}) awakened by {actor}. Counts: {awake} active, {sleeping} sleeping ({total} living).",
    waypointReached: "Passed route waypoint {waypoint} at {km} km.",
    approachReached: "Reached orbital approach over {destination} at {km} km.",
    landed: "Landed at {destination} under {actor}: {total} rescued ({awake} active, {cryo} in cryo).",
    personLost: "{name} lost from active duty ({awake} active, {sleeping} sleeping remaining).",
    personExiled: "{name} departed through the airlock ({awake} active, {sleeping} sleeping remaining).",
    emergencyTasksSuspended: "Zero active crew: automation suspended tasks and proposed awakening ({sleeping} sleeping remaining).",
    crewExhausted: "Crew exhaustion recorded: zero active crew and zero sleeping pods remaining.",
  },
};

export const arkCopy: Copy<typeof en> = {
  en,
  ru: {
    title: "Ковчег и криоархив",
    subtitle:
      "Ведите защищённое ядро с криоархивом к заданному игрой месту высадки и учитывайте каждого активного участника и спящего колониста.",
    refresh: "Обновить",
    retry: "Повторить",
    loading: "Загрузка телеметрии ковчега…",
    loadFailed: "Не удалось загрузить состояние ковчега. Проверьте соединение и повторите попытку.",
    pausedNotice: "Полёт на паузе. Пробег, пробуждение и высадка приостановлены до возобновления полёта.",
    readOnlyNotice: "Только владелец корабля может пробуждать людей и подтверждать высадку.",

    phaseInTransit: "В пути",
    phaseApproachReady: "Готов к посадке",
    phaseLanded: "Высадка завершена",

    coreBadge: "Защищённое ядро 01",
    coreCardTitle: "Защищённое ядро ковчега",
    coreModuleLabel: "Модуль 01 · Пилотная кабина и криоядро",
    coreImmutable: "Неотсоединяемый · Защищён",
    coreCryoBuilt: "Криогалерея (16) подключена",
    coreCryoNotBuilt: "Криоархив в ядре (Криогалерея 16 ещё не построена)",
    coreProtectionNote:
      "Ядро 01 защищено правилами верфи от отсоединения: оно удерживает ковчег и капсулы спящих.",

    countSleeping: "Спят в крио",
    countAwake: "Активны на борту",
    countTotalLiving: "Всего живых",
    berthsSummary: "Койки: занято {occupied} из {capacity} (свободно {available})",
    berthsFullHint:
      "Свободных коек нет. Постройте Жилой блок (10) или Каюты экипажа (25) в Верфи перед новым пробуждением.",
    invariantHint: "Пробуждение переводит одного человека из крио в активный состав без изменения общего числа живых.",

    voyageTitle: "Маршрут к заданной игрой цели",
    destinationBadge: "Задано игрой",
    coveredLabel: "Пройдено",
    remainingLabel: "Осталось до цели",
    flightTimeLabel: "Активное время пути",
    nearestLabel: "Ближайший ориентир",
    finalSiteLabel: "Место высадки",
    kmUnit: "км",
    reachedBadge: "Пройдено",
    upcomingBadge: "Впереди",
    destinationMarker: "Высадка",

    tabArchive: "Состав и криоархив",
    tabLanding: "Высадка и спасённые",
    tabHistory: "История пути",

    activeSectionTitle: "Активный состав на борту",
    archiveSectionTitle: "Капсулы криоархива",
    noActiveCrew: "Активных участников на борту пока нет.",
    kindCaptain: "Капитан",
    kindHuman: "Участник",
    kindAgent: "Сотрудник",
    kindAwakened: "Пробуждён",

    filterAll: "Все капсулы",
    filterSleeping: "Спящие",
    filterAwake: "Пробуждённые",
    podLabel: "Капсула",
    statusSleeping: "Спит",
    statusAwake: "Бодрствует",
    wokeAtLabel: "Пробуждён на {km} км",
    awakenButton: "Пробудить",
    awakeningBusy: "Пробуждение…",
    confirmTitle: "Подтвердить пробуждение · {name} ({pod})",
    confirmBody:
      "{name} ({role}) покинет капсулу {pod} на 1-м уровне и займёт 1 свободную койку ({nextOccupied} из {capacity}). Общее число живых останется {total}.",
    confirmAction: "Подтвердить пробуждение",
    cancelAction: "Отмена",
    awakenedFeedback: "{name} пробуждён(а) из {pod}. Общее число живых не изменилось ({total}).",

    landingPendingTitle: "Цель высадки впереди",
    landingPendingBody:
      "Продолжайте активный полёт до точки «{destination}». До выхода на посадку осталось {remaining} км.",
    landingReadyTitle: "Орбитальный заход готов",
    landingReadyBody:
      "Ковчег достиг точки «{destination}» ({distance} км). Подтвердите высадку, чтобы зафиксировать список спасённых и историю пути.",
    landingNoteLabel: "Запись капитана в журнал высадки (необязательно)",
    landingNotePlaceholder: "Зафиксируйте координаты посадки или заметку для итогового манифеста…",
    landButton: "Подтвердить высадку",
    landingBusy: "Высадка…",
    landedBannerTitle: "Высадка подтверждена",
    landedBannerMeta: "Место: {destination} · Подтвердил(а): {actor} · {distance} км · {duration}",
    landedRescuedTotal: "Всего спасено",
    landedAwakeCount: "Активных на борту",
    landedCryoCount: "Доставлены в крио",
    landedNoteLabel: "Заметка капитана",
    rescuedManifestTitle: "Список спасённых людей",

    historyEmpty: "Записей истории пути пока нет.",
    historyAtKm: "{km} км",

    waypoints: {
      "cinder-relay": "Релей «Пепел»",
      "vesper-well": "Колодец Веспер",
      "aurora-shelf": "Шельф Авроры",
      "new-horizon-basin": "Бассейн Нового Горизонта",
    },

    roles: {
      "cryo-steward": "Смотритель криоархива",
      "hull-technician": "Техник корпуса",
      botanist: "Ботаник",
      medic: "Медик",
      engineer: "Инженер",
      navigator: "Штурман",
      chemist: "Химик",
      geologist: "Геолог",
      hydroponist: "Гидропонист",
      architect: "Архитектор базы",
      "comms-tech": "Связист",
      surveyor: "Топограф поверхности",
    },

    errors: {
      no_free_berth: "Свободных коек нет. Сначала постройте Жилой блок (10) или Каюты экипажа (25).",
      confirmation_required: "Для пробуждения требуется явное подтверждение капитана с кодом капсулы.",
      duplicate_request: "Этот запрос на пробуждение уже обработан.",
      target_not_reached: "Высадка недоступна, пока ковчег не достигнет заданного игрой места высадки.",
      already_landed: "Ковчег уже совершил высадку, итоговый список спасённых закрыт.",
      already_awake: "Этот колонист уже пробуждён.",
      pod_not_found: "Указанная криокапсула не найдена в архиве.",
      paused: "Команды ковчега недоступны, пока корабль на паузе.",
      owner_required: "Только владелец корабля может управлять ковчегом.",
      unauthorized: "Войдите в систему, чтобы управлять ковчегом.",
      revision_conflict: "Состояние ковчега обновилось параллельно. Данные обновлены — повторите действие.",
      note_too_long: "Заметка капитана длиннее допустимых 240 символов.",
      storage_quota: "Недостаточно места для сохранения состояния ковчега.",
      storage_error: "Не удалось сохранить состояние ковчега на сервере.",
      generic: "Не удалось выполнить команду ковчега. Обновите данные и повторите.",
    },

    logTemplates: {
      voyageStarted: "Ковчег вышел к точке «{destination}»: {awake} активных, {sleeping} в крио (всего живых: {total}).",
      awakened: "{name} ({pod}) пробуждён(а) капитаном {actor}. На борту: {awake} активных, {sleeping} спят (живых: {total}).",
      waypointReached: "Пройден ориентир «{waypoint}» на отметке {km} км.",
      approachReached: "Достигнут заход на посадку у «{destination}» на отметке {km} км.",
      landed: "Высадка в точке «{destination}» ({actor}): спасено {total} ({awake} активных, {cryo} в крио).",
      personLost: "{name} выбыл(а) из активного состава (осталось: {awake} активных, {sleeping} спящих).",
      personExiled: "{name} покинул(а) борт через шлюз (осталось: {awake} активных, {sleeping} спящих).",
      emergencyTasksSuspended: "На борту не осталось активных людей: автоматика приостановила задания и предложила пробуждение (спящих: {sleeping}).",
      crewExhausted: "Зафиксирован исход исчерпания экипажа: активных и спящих больше нет.",
    },
  },
  "pt-BR": {
    title: "Arca e Crioarquivo",
    subtitle:
      "Conduza o núcleo protegido com o crioarquivo até o ponto de pouso definido pelo jogo, contabilizando cada tripulante ativo e colono adormecido.",
    refresh: "Atualizar",
    retry: "Tentar novamente",
    loading: "Carregando telemetria da arca…",
    loadFailed: "Não foi possível carregar a telemetria da arca. Verifique a conexão e tente novamente.",
    pausedNotice: "O voo está em pausa. Distância, despertar e pouso ficam suspensos até retomar o voo.",
    readOnlyNotice: "Somente o proprietário da nave pode despertar colonos ou confirmar o pouso.",

    phaseInTransit: "Em trânsito",
    phaseApproachReady: "Aproximação pronta",
    phaseLanded: "Pousada",

    coreBadge: "Núcleo protegido 01",
    coreCardTitle: "Núcleo Protegido da Arca",
    coreModuleLabel: "Módulo 01 · Cabine de Pilotagem e Crionúcleo",
    coreImmutable: "Indestacável · Protegido",
    coreCryoBuilt: "Galeria Criogênica (16) conectada",
    coreCryoNotBuilt: "Arquivo no núcleo ativo (Galeria Criogênica 16 ainda não construída)",
    coreProtectionNote:
      "O módulo núcleo 01 é protegido pelas regras do estaleiro contra remoção e mantém a arca e as cápsulas.",

    countSleeping: "Em criogenia",
    countAwake: "Ativos a bordo",
    countTotalLiving: "Total vivos",
    berthsSummary: "Beliches: {occupied} / {capacity} ocupados ({available} livres)",
    berthsFullHint:
      "Todos os beliches estão ocupados. Construa o Bloco Residencial (10) ou Cabines da Tripulação (25) no Estaleiro antes de despertar outro colono.",
    invariantHint: "Despertar move um colono da criogenia para serviço ativo sem alterar o total de pessoas vivas.",

    voyageTitle: "Rota para o Destino Definido pelo Jogo",
    destinationBadge: "Definido pelo jogo",
    coveredLabel: "Distância percorrida",
    remainingLabel: "Restante até o destino",
    flightTimeLabel: "Tempo ativo de voo",
    nearestLabel: "Próximo marco",
    finalSiteLabel: "Local de pouso",
    kmUnit: "km",
    reachedBadge: "Alcançado",
    upcomingBadge: "À frente",
    destinationMarker: "Pouso",

    tabArchive: "Tripulação e Crioarquivo",
    tabLanding: "Pouso e Resgatados",
    tabHistory: "Histórico da Viagem",

    activeSectionTitle: "Tripulação Ativa a Bordo",
    archiveSectionTitle: "Cápsulas do Crioarquivo",
    noActiveCrew: "Nenhum tripulante ativo registrado ainda.",
    kindCaptain: "Capitão",
    kindHuman: "Tripulante",
    kindAgent: "Agente",
    kindAwakened: "Desperto",

    filterAll: "Todas",
    filterSleeping: "Adormecidos",
    filterAwake: "Despertos",
    podLabel: "Cápsula",
    statusSleeping: "Adormecido",
    statusAwake: "Desperto",
    wokeAtLabel: "Desperto aos {km} km",
    awakenButton: "Despertar",
    awakeningBusy: "Despertando…",
    confirmTitle: "Confirmar Despertar · {name} ({pod})",
    confirmBody:
      "{name} ({role}) sairá da cápsula {pod} no nível 1 e ocupará 1 beliche livre ({nextOccupied} / {capacity}). O total de vivos permanece {total}.",
    confirmAction: "Confirmar despertar",
    cancelAction: "Cancelar",
    awakenedFeedback: "{name} desperto(a) da {pod}. Total de vivos inalterado ({total}).",

    landingPendingTitle: "Local de Pouso à Frente",
    landingPendingBody:
      "Continue o voo ativo até alcançar {destination}. Faltam {remaining} km para a aproximação final.",
    landingReadyTitle: "Aproximação Orbital Pronta",
    landingReadyBody:
      "A arca alcançou {destination} ({distance} km). Confirme o pouso para registrar todos os resgatados e o histórico da jornada.",
    landingNoteLabel: "Nota do capitão no registro de pouso (opcional)",
    landingNotePlaceholder: "Registre coordenadas do pouso ou observações para o manifesto…",
    landButton: "Confirmar pouso",
    landingBusy: "Pousando…",
    landedBannerTitle: "Pouso Confirmado",
    landedBannerMeta: "Local: {destination} · Registrado por {actor} · {distance} km · {duration}",
    landedRescuedTotal: "Total resgatados",
    landedAwakeCount: "Ativos no pouso",
    landedCryoCount: "Entregues em criogenia",
    landedNoteLabel: "Nota do capitão",
    rescuedManifestTitle: "Manifesto de Pessoas Resgatadas",

    historyEmpty: "Ainda não há registros de viagem.",
    historyAtKm: "{km} km",

    waypoints: {
      "cinder-relay": "Retransmissor Cinza",
      "vesper-well": "Poço de Vésper",
      "aurora-shelf": "Plataforma Aurora",
      "new-horizon-basin": "Bacia Novo Horizonte",
    },

    roles: {
      "cryo-steward": "Guardião Criogênico",
      "hull-technician": "Técnico de Casco",
      botanist: "Botânico",
      medic: "Médico",
      engineer: "Engenheiro",
      navigator: "Navegador",
      chemist: "Químico",
      geologist: "Geólogo",
      hydroponist: "Hidroponista",
      architect: "Arquiteto de Habitat",
      "comms-tech": "Especialista em Rádio",
      surveyor: "Topógrafo de Superfície",
    },

    errors: {
      no_free_berth: "Não há beliche livre. Construa o Bloco Residencial (10) ou Cabines da Tripulação (25) primeiro.",
      confirmation_required: "É necessária confirmação explícita do capitão com o código da cápsula.",
      duplicate_request: "Esta solicitação de despertar já foi processada.",
      target_not_reached: "O pouso só fica disponível após alcançar o local de pouso definido pelo jogo.",
      already_landed: "A arca já pousou e selou o manifesto de resgatados.",
      already_awake: "Este colono já está desperto.",
      pod_not_found: "Cápsula criogênica não encontrada no arquivo.",
      paused: "Os comandos da arca ficam bloqueados enquanto a nave está em pausa.",
      owner_required: "Somente o proprietário da nave pode emitir comandos da arca.",
      unauthorized: "Faça login para gerenciar a arca.",
      revision_conflict: "O estado da arca mudou em paralelo. Telemetria atualizada — tente novamente.",
      note_too_long: "A nota de pouso excede o limite de 240 caracteres.",
      storage_quota: "Espaço insuficiente para salvar o estado da arca.",
      storage_error: "Falha ao salvar o estado da arca no servidor.",
      generic: "Falha no comando da arca. Atualize e tente novamente.",
    },

    logTemplates: {
      voyageStarted: "A arca partiu para {destination}: {awake} ativos, {sleeping} em criogenia ({total} vivos).",
      awakened: "{name} ({pod}) desperto(a) por {actor}. Contagem: {awake} ativos, {sleeping} em criogenia ({total} vivos).",
      waypointReached: "Marco de rota {waypoint} ultrapassado aos {km} km.",
      approachReached: "Aproximação orbital alcançada em {destination} aos {km} km.",
      landed: "Pouso concluído em {destination} sob {actor}: {total} resgatados ({awake} ativos, {cryo} em criogenia).",
      personLost: "{name} perdido(a) do serviço ativo ({awake} ativos, {sleeping} em criogenia restantes).",
      personExiled: "{name} partiu pela eclusa ({awake} ativos, {sleeping} em criogenia restantes).",
      emergencyTasksSuspended: "Sem tripulação ativa: a automação suspendeu as tarefas e propôs despertar ({sleeping} adormecidos restantes).",
      crewExhausted: "Desfecho de esgotamento da tripulação registrado: nenhum ativo ou adormecido restante.",
    },
  },
};

export type ArkCopy = typeof en;

export function fillTemplate(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => String(vars[key] ?? ""));
}

export function formatNumber(value: number, language: Language): string {
  const locale = language === "ru" ? "ru-RU" : language === "pt-BR" ? "pt-BR" : "en-US";
  return new Intl.NumberFormat(locale).format(value);
}

export function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const hrs = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  return `${String(hrs).padStart(2, "0")}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function waypointName(copy: ArkCopy, key: string): string {
  return copy.waypoints[key] ?? key;
}

export function roleName(copy: ArkCopy, roleKey: string): string {
  return copy.roles[roleKey] ?? roleKey;
}

export function personKindLabel(copy: ArkCopy, kind: string): string {
  switch (kind) {
    case "captain":
      return copy.kindCaptain;
    case "agent":
      return copy.kindAgent;
    case "awakened":
      return copy.kindAwakened;
    default:
      return copy.kindHuman;
  }
}

export function errorMessage(copy: ArkCopy, code?: string): string {
  if (code) {
    const matched = copy.errors[code];
    if (matched) return matched;
  }
  return copy.errors.generic ?? "Ark command failed.";
}

export function formatJourneyEntry(entry: JourneyLogEntry, copy: ArkCopy, language: Language): string {
  const meta = entry.meta ?? {};
  const str = (key: string, fallback = "") => (typeof meta[key] === "string" ? (meta[key] as string) : fallback);
  const num = (key: string, fallback = 0) => (typeof meta[key] === "number" ? (meta[key] as number) : fallback);

  switch (entry.kind) {
    case "voyage-started":
      return fillTemplate(copy.logTemplates.voyageStarted, {
        destination: waypointName(copy, str("destinationKey", "new-horizon-basin")),
        awake: num("awake", 1),
        sleeping: num("sleeping", 10),
        total: num("totalLiving", 11),
      });
    case "awakened":
      return fillTemplate(copy.logTemplates.awakened, {
        name: str("name"),
        pod: str("podCode"),
        actor: str("actor"),
        awake: num("awake"),
        sleeping: num("sleeping"),
        total: num("totalLiving"),
      });
    case "waypoint-reached":
      return fillTemplate(copy.logTemplates.waypointReached, {
        waypoint: waypointName(copy, str("waypointKey")),
        km: formatNumber(num("distanceKm", entry.atKm), language),
      });
    case "approach-reached":
      return fillTemplate(copy.logTemplates.approachReached, {
        destination: waypointName(copy, str("destinationKey", "new-horizon-basin")),
        km: formatNumber(num("distanceKm", entry.atKm), language),
      });
    case "landed":
      return fillTemplate(copy.logTemplates.landed, {
        destination: waypointName(copy, str("destinationKey", "new-horizon-basin")),
        actor: str("actor"),
        total: num("totalRescued"),
        awake: num("awakeAtLanding"),
        cryo: num("cryoDelivered"),
      });
    case "person-lost":
      return fillTemplate(copy.logTemplates.personLost, {
        name: str("name"),
        awake: num("awake"),
        sleeping: num("sleeping"),
      });
    case "person-exiled":
      return fillTemplate(copy.logTemplates.personExiled, {
        name: str("name"),
        awake: num("awake"),
        sleeping: num("sleeping"),
      });
    case "emergency-tasks-suspended":
      return fillTemplate(copy.logTemplates.emergencyTasksSuspended, {
        sleeping: num("sleeping"),
      });
    case "crew-exhausted":
      return copy.logTemplates.crewExhausted;
    default:
      return entry.summary;
  }
}
