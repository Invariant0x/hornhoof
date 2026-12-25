import { fillTemplate, formatNumber, type Copy, type Language } from "#locale";
import type { JourneyLogEntry } from "./client";

const en = {
  title: "Ark & Cryo-Archive",
  refresh: "Refresh",
  retry: "Retry",
  loading: "Loading ark telemetry…",
  loadFailed: "Could not load ark telemetry. Check the connection and try again.",
  pausedNotice: "Flight paused: distance and awakening are on hold.",
  readOnlyNotice: "Only the ship owner can awaken colonists.",

  coreBadge: "Protected core 01",
  coreCardTitle: "Protected Ark Core",
  coreModuleLabel: "Module 01 · Pilot Cabin & Cryo Core",
  coreImmutable: "Non-detachable · Protected",
  coreCryoBuilt: "Cryo Gallery (16) connected",
  coreCryoNotBuilt: "Core archive active (Cryo Gallery 16 not yet built)",
  coreProtectionNote:
    "The core holds the ark and the sleepers’ pods.",

  countSleeping: "Sleeping in cryo",
  countAwake: "Active on board",
  countTotalLiving: "Total living",
  berthsSummary: "Berths: {occupied} / {capacity} occupied ({available} free)",
  berthsFullHint:
    "No free berths. Build Living Quarters (10) or Crew Quarters (25) in the Shipyard.",

  voyageTitle: "Active Flight",
  speedBadge: "Speed: {speed} km/s",
  coveredLabel: "Distance covered",
  flightTimeLabel: "Active company time",
  kmUnit: "km",

  tabArchive: "Crew & Cryo-Archive",
  tabHistory: "History",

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
  statusDeceased: "Deceased",
  statusExiled: "Exiled",
  wokeAtLabel: "Awakened at {km} km",
  awakenButton: "Awaken",
  awakeningBusy: "Waking…",
  confirmTitle: "Confirm Awakening · {name} ({pod})",
  confirmBody:
    "{name} ({role}) leaves pod {pod} and takes a berth ({nextOccupied} of {capacity}).",
  confirmAction: "Confirm awakening",
  cancelAction: "Cancel",
  awakenedFeedback: "{name} awakened from {pod}.",

  historyEmpty: "No journey records yet.",
  historyAtKm: "{km} km",
  legacyRecordPlace: "historical sector",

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
    already_awake: "This colonist is already awake.",
    not_sleeping: "This colonist is no longer in cryo stasis.",
    pod_not_found: "That cryo pod was not found in the archive.",
    paused: "Ark commands are blocked while the ship is paused.",
    owner_required: "Only the ship owner can issue ark commands.",
    unauthorized: "Sign in to manage the ark.",
    revision_conflict: "Ark state changed in another session. Telemetry was refreshed — try again.",
    storage_quota: "Not enough storage space to save ark state.",
    storage_error: "Failed to save ark state on the server.",
    generic: "Ark command failed. Refresh and try again.",
  } as Record<string, string>,

  logTemplates: {
    voyageStarted: "Ark departed: {awake} active, {sleeping} sleeping ({total} total living).",
    awakened: "{name} ({pod}) awakened by {actor}. Counts: {awake} active, {sleeping} sleeping ({total} living).",
    voyageEnded: "The ship was wrecked: the goal “{goal}” failed.",
    personLost: "{name} lost from active duty ({awake} active, {sleeping} sleeping remaining).",
    personExiled: "{name} departed through the airlock ({awake} active, {sleeping} sleeping remaining).",
    legacyWaypoint: "Historical record: passed {place} at {km} km.",
    legacyApproach: "Historical record: reached {place} at {km} km.",
    legacyLanded: "Historical record logged by {actor}: {total} total ({awake} active, {cryo} in cryo).",
    legacyTasksSuspended: "Historical record: zero active crew ({sleeping} sleeping remaining).",
    crewExhausted: "Historical record: zero active crew and zero sleeping pods remaining.",
  },
};

export const arkCopy: Copy<typeof en> = {
  en,
  ru: {
    title: "Ковчег и криоархив",
    refresh: "Обновить",
    retry: "Повторить",
    loading: "Загрузка телеметрии ковчега…",
    loadFailed: "Не удалось загрузить состояние ковчега. Проверьте соединение и повторите попытку.",
    pausedNotice: "Полёт на паузе: пробег и пробуждение стоят.",
    readOnlyNotice: "Только владелец корабля может пробуждать людей.",

    coreBadge: "Защищённое ядро 01",
    coreCardTitle: "Защищённое ядро ковчега",
    coreModuleLabel: "Модуль 01 · Пилотная кабина и криоядро",
    coreImmutable: "Неотсоединяемый · Защищён",
    coreCryoBuilt: "Криогалерея (16) подключена",
    coreCryoNotBuilt: "Криоархив в ядре (Криогалерея 16 ещё не построена)",
    coreProtectionNote:
      "В ядре ковчег и капсулы спящих.",

    countSleeping: "Спят в крио",
    countAwake: "Активны на борту",
    countTotalLiving: "Всего живых",
    berthsSummary: "Койки: занято {occupied} из {capacity} (свободно {available})",
    berthsFullHint:
      "Свободных коек нет. Постройте Жилой блок (10) или Каюты экипажа (25) в Верфи.",

    voyageTitle: "Активный полёт",
    speedBadge: "Скорость: {speed} км/с",
    coveredLabel: "Пройденное расстояние",
    flightTimeLabel: "Активное время компании",
    kmUnit: "км",

    tabArchive: "Состав и криоархив",
    tabHistory: "История",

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
    statusDeceased: "Погиб",
    statusExiled: "Изгнан",
    wokeAtLabel: "Пробуждён на {km} км",
    awakenButton: "Пробудить",
    awakeningBusy: "Пробуждение…",
    confirmTitle: "Подтвердить пробуждение · {name} ({pod})",
    confirmBody:
      "{name} ({role}) выйдет из капсулы {pod} и займёт койку ({nextOccupied} из {capacity}).",
    confirmAction: "Подтвердить пробуждение",
    cancelAction: "Отмена",
    awakenedFeedback: "{name} пробуждён(а) из {pod}.",

    historyEmpty: "Записей истории пока нет.",
    historyAtKm: "{km} км",
    legacyRecordPlace: "архивный сектор",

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
      already_awake: "Этот колонист уже пробуждён.",
      not_sleeping: "Этот колонист больше не находится в криосне.",
      pod_not_found: "Указанная криокапсула не найдена в архиве.",
      paused: "Команды ковчега недоступны, пока корабль на паузе.",
      owner_required: "Только владелец корабля может управлять ковчегом.",
      unauthorized: "Войдите в систему, чтобы управлять ковчегом.",
      revision_conflict: "Состояние ковчега обновилось параллельно. Данные обновлены — повторите действие.",
      storage_quota: "Недостаточно места для сохранения состояния ковчега.",
      storage_error: "Не удалось сохранить состояние ковчега на сервере.",
      generic: "Не удалось выполнить команду ковчега. Обновите данные и повторите.",
    },

    logTemplates: {
      voyageStarted: "Ковчег вышел в полёт: {awake} активных, {sleeping} в крио (всего живых: {total}).",
      awakened: "{name} ({pod}) пробуждён(а) капитаном {actor}. На борту: {awake} активных, {sleeping} спят (живых: {total}).",
      voyageEnded: "Корабль разбился: цель «{goal}» провалена.",
      personLost: "{name} выбыл(а) из активного состава (осталось: {awake} активных, {sleeping} спящих).",
      personExiled: "{name} покинул(а) борт через шлюз (осталось: {awake} активных, {sleeping} спящих).",
      legacyWaypoint: "Архивная запись: пройден {place} на отметке {km} км.",
      legacyApproach: "Архивная запись: достигнут {place} на отметке {km} км.",
      legacyLanded: "Архивная запись ({actor}): всего {total} ({awake} активных, {cryo} в крио).",
      legacyTasksSuspended: "Архивная запись: активных людей не осталось (спящих: {sleeping}).",
      crewExhausted: "Архивная запись: активных и спящих больше нет.",
    },
  },
  "pt-BR": {
    title: "Arca e Crioarquivo",
    refresh: "Atualizar",
    retry: "Tentar novamente",
    loading: "Carregando telemetria da arca…",
    loadFailed: "Não foi possível carregar a telemetria da arca. Verifique a conexão e tente novamente.",
    pausedNotice: "Voo em pausa: distância e despertar parados.",
    readOnlyNotice: "Somente o proprietário da nave pode despertar colonos.",

    coreBadge: "Núcleo protegido 01",
    coreCardTitle: "Núcleo Protegido da Arca",
    coreModuleLabel: "Módulo 01 · Cabine de Pilotagem e Crionúcleo",
    coreImmutable: "Indestacável · Protegido",
    coreCryoBuilt: "Galeria Criogênica (16) conectada",
    coreCryoNotBuilt: "Arquivo no núcleo ativo (Galeria Criogênica 16 ainda não construída)",
    coreProtectionNote:
      "O núcleo guarda a arca e as cápsulas dos adormecidos.",

    countSleeping: "Em criogenia",
    countAwake: "Ativos a bordo",
    countTotalLiving: "Total vivos",
    berthsSummary: "Beliches: {occupied} / {capacity} ocupados ({available} livres)",
    berthsFullHint:
      "Sem leitos livres. Construa o Bloco Residencial (10) ou as Cabines (25) no Estaleiro.",

    voyageTitle: "Voo ativo",
    speedBadge: "Velocidade: {speed} km/s",
    coveredLabel: "Distância percorrida",
    flightTimeLabel: "Tempo ativo da empresa",
    kmUnit: "km",

    tabArchive: "Tripulação e Crioarquivo",
    tabHistory: "Histórico",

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
    statusDeceased: "Falecido",
    statusExiled: "Exilado",
    wokeAtLabel: "Desperto aos {km} km",
    awakenButton: "Despertar",
    awakeningBusy: "Despertando…",
    confirmTitle: "Confirmar Despertar · {name} ({pod})",
    confirmBody:
      "{name} ({role}) sai da cápsula {pod} e ocupa um leito ({nextOccupied} de {capacity}).",
    confirmAction: "Confirmar despertar",
    cancelAction: "Cancelar",
    awakenedFeedback: "{name} despertou de {pod}.",

    historyEmpty: "Ainda não há registros.",
    historyAtKm: "{km} km",
    legacyRecordPlace: "setor histórico",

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
      already_awake: "Este colono já está desperto.",
      not_sleeping: "Este colono não está mais em criogenia.",
      pod_not_found: "Cápsula criogênica não encontrada no arquivo.",
      paused: "Os comandos da arca ficam bloqueados enquanto a nave está em pausa.",
      owner_required: "Somente o proprietário da nave pode emitir comandos da arca.",
      unauthorized: "Faça login para gerenciar a arca.",
      revision_conflict: "O estado da arca mudou em paralelo. Telemetria atualizada — tente novamente.",
      storage_quota: "Espaço insuficiente para salvar o estado da arca.",
      storage_error: "Falha ao salvar o estado da arca no servidor.",
      generic: "Falha no comando da arca. Atualize e tente novamente.",
    },

    logTemplates: {
      voyageStarted: "A arca partiu: {awake} ativos, {sleeping} em criogenia ({total} vivos).",
      awakened: "{name} ({pod}) desperto(a) por {actor}. Contagem: {awake} ativos, {sleeping} em criogenia ({total} vivos).",
      voyageEnded: "A nave foi destruída: o objetivo “{goal}” fracassou.",
      personLost: "{name} perdido(a) do serviço ativo ({awake} ativos, {sleeping} em criogenia restantes).",
      personExiled: "{name} partiu pela eclusa ({awake} ativos, {sleeping} em criogenia restantes).",
      legacyWaypoint: "Registro histórico: passou por {place} aos {km} km.",
      legacyApproach: "Registro histórico: alcançou {place} aos {km} km.",
      legacyLanded: "Registro histórico ({actor}): total {total} ({awake} ativos, {cryo} em criogenia).",
      legacyTasksSuspended: "Registro histórico: nenhum tripulante ativo ({sleeping} adormecidos restantes).",
      crewExhausted: "Registro histórico: nenhum ativo ou adormecido restante.",
    },
  },
};

export type ArkCopy = typeof en;

export function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const hrs = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  return `${String(hrs).padStart(2, "0")}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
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
  const message = code && Object.hasOwn(copy.errors, code) && copy.errors[code];
  return message || copy.errors.generic || "Ark command failed.";
}

/** The one line of a wreck, for the journey and for the bridge. */
export function wreckLine(copy: ArkCopy, goal: string): string {
  return fillTemplate(copy.logTemplates.voyageEnded, { goal });
}

export function formatJourneyEntry(entry: JourneyLogEntry, copy: ArkCopy, language: Language): string {
  const meta = entry.meta ?? {};
  const str = (key: string, fallback = "") => (typeof meta[key] === "string" ? (meta[key] as string) : fallback);
  const num = (key: string, fallback = 0) => (typeof meta[key] === "number" ? (meta[key] as number) : fallback);

  switch (entry.kind) {
    case "voyage-started":
      return fillTemplate(copy.logTemplates.voyageStarted, {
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
    case "voyage-ended":
      return wreckLine(copy, str("goal"));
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
    case "waypoint-reached":
      return fillTemplate(copy.logTemplates.legacyWaypoint, {
        place: copy.legacyRecordPlace,
        km: formatNumber(num("distanceKm", entry.atKm), language),
      });
    case "approach-reached":
      return fillTemplate(copy.logTemplates.legacyApproach, {
        place: copy.legacyRecordPlace,
        km: formatNumber(num("distanceKm", entry.atKm), language),
      });
    case "landed":
      return fillTemplate(copy.logTemplates.legacyLanded, {
        actor: str("actor"),
        total: num("totalRescued"),
        awake: num("awakeAtLanding"),
        cryo: num("cryoDelivered"),
      });
    case "emergency-tasks-suspended":
      return fillTemplate(copy.logTemplates.legacyTasksSuspended, {
        sleeping: num("sleeping"),
      });
    case "crew-exhausted":
      return copy.logTemplates.crewExhausted;
    default:
      return entry.summary;
  }
}
