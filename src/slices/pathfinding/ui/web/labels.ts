import type { Copy } from "#locale";
import type {
  BranchKind,
  EtaEstimate,
  HazardLevel,
  IntelConfidence,
  PathfindingLogEntry,
  PathPhase,
} from "./client";

export function formatFlightClock(ms: number): string {
  const totalSec = Math.ceil(Math.max(0, ms) / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export interface PathfindingLabels {
  title: string;
  subtitle: string;
  refresh: string;
  loading: string;
  retry: string;
  pausedNotice: string;
  readOnlyOwnerNotice: string;
  noScoutsNotice: string;
  departedScoutNotice: (id: string) => string;
  postLostBanner: string;
  phaseBadge: (phase: PathPhase, paused: boolean) => string;
  forkBadge: (index: number) => string;
  sectorName: (sectorKey: string, legIndex: number, fallback?: string) => string;
  branchTitle: (kind: BranchKind) => string;
  branchKindLabel: (kind: BranchKind) => string;
  branchHazardSummary: (kind: BranchKind, confidence: IntelConfidence, available: boolean) => string;
  branchFindingsSummary: (kind: BranchKind, confidence: IntelConfidence, available: boolean) => string;
  branchUncertaintyNote: (kind: BranchKind, confidence: IntelConfidence, available: boolean) => string | null;
  scoutReportSummary: (scoutName: string, sectorLabel: string, withScoutPost: boolean) => string;
  logKindLabel: (kind: string) => string;
  logSummary: (entry: PathfindingLogEntry) => string;
  transitCardTitle: string;
  transitRouteLabel: (origin: string, destination: string) => string;
  transitRemainingLabel: string;
  transitDistanceLabel: string;
  transitSpeedLabel: string;
  transitPausedHint: string;
  transitLockedHint: (destination: string) => string;
  transitPostLostHint: string;
  scoutCardTitle: string;
  modeSharedBridge: string;
  modeScoutPost: string;
  postOfflineHint: string;
  postOnlineHint: string;
  scoutSelectLabel: string;
  unassignedScout: string;
  departedScout: (id: string) => string;
  assignScoutButton: string;
  runScoutButton: string;
  scoutingBusy: string;
  forkCardTitle: string;
  statAvailable: string;
  statDistance: string;
  statConfidence: string;
  tabFork: string;
  tabHistory: (n: number) => string;
  tabLog: (n: number) => string;
  confidenceLabel: (c: IntelConfidence) => string;
  hazardLabel: (h: HazardLevel) => string;
  etaText: (eta: EtaEstimate) => string;
  durationMinutes: (ms: number) => string;
  distanceKm: (km: number) => string;
  speedKmPerSec: (speed: number) => string;
  baseRouteBadge: string;
  extraBranchBadge: string;
  lockedPostBadge: string;
  uncertainBadge: string;
  metricDestination: string;
  metricEta: string;
  metricHazards: string;
  metricFindings: string;
  reportBy: (name: string) => string;
  inboxDeliveredBadge: (lid: string) => string;
  deduplicatedBadge: string;
  captainDecisionTitle: string;
  captainNoteLabel: string;
  captainNotePlaceholder: string;
  selectBranchButton: string;
  selectedBranchBadge: string;
  commitDecisionButton: (branchTitle: string) => string;
  lockedBranchHint: string;
  captainOnlyDecisionHint: string;
  scoutSavedNotice: string;
  scoutCompleteNotice: string;
  decisionCommittedNotice: (branchTitle: string, destination: string) => string;
  emptyHistory: string;
  emptyLog: string;
  statusInTransit: string;
  statusArrived: string;
  baseFallbackBadge: string;
  decidedBy: (name: string) => string;
  scoutedBy: (name: string) => string;
}

const SECTORS_EN: Record<string, string> = {
  "kepler-origin": "Kepler Drift Junction",
  "inner-beacon": "Inner Beacon Basin",
  "solstice-relay": "Solstice Relay Spine",
  "aurelia-main": "Aurelia Main Channel",
  "polaris-outer": "Polaris Outer Lane",
  "shear-ridge": "Shear Ridge Crossing",
  "vespera-trench": "Vespera Gravity Trench",
  "caldera-belt": "Caldera Thermal Belt",
  "pyre-shoals": "Pyre Dust Shoals",
  "quiet-slipstream": "Quiet Slipstream Pocket",
  "halcyon-saddle": "Halcyon Shadow Saddle",
  "cygni-alcove": "Cygni Drift Alcove",
  "boreal-gap": "Boreal Shelter Gap",
  "helios-rim": "Helios Rim Approach",
};

const SECTORS_RU: Record<string, string> = {
  "kepler-origin": "Развилка дрейфа Кеплера",
  "inner-beacon": "Бассейн внутренних маяков",
  "solstice-relay": "Ретрансляционный хребет Солнцестояния",
  "aurelia-main": "Главный канал Аурелии",
  "polaris-outer": "Внешняя трасса Поляриса",
  "shear-ridge": "Перевал Сдвигового хребта",
  "vespera-trench": "Гравитационный жёлоб Весперы",
  "caldera-belt": "Термальный пояс Кальдеры",
  "pyre-shoals": "Пылевые отмели Пайра",
  "quiet-slipstream": "Тихий карман слипстрима",
  "halcyon-saddle": "Теневое седло Гальциона",
  "cygni-alcove": "Дрейфовая бухта Лебедя",
  "boreal-gap": "Укрытый проход Борея",
  "helios-rim": "Подход к краю Гелиоса",
};

const SECTORS_PT: Record<string, string> = {
  "kepler-origin": "Junção de Deriva Kepler",
  "inner-beacon": "Bacia dos Faróis Internos",
  "solstice-relay": "Eixo de Relés Solstício",
  "aurelia-main": "Canal Principal de Aurélia",
  "polaris-outer": "Faixa Externa de Polaris",
  "shear-ridge": "Travessia da Crista de Cisalhamento",
  "vespera-trench": "Fossa Gravitacional de Véspera",
  "caldera-belt": "Cinturão Térmico de Caldera",
  "pyre-shoals": "Bancos de Poeira de Pyre",
  "quiet-slipstream": "Bolsão Calmo de Fluxo",
  "halcyon-saddle": "Sela Sombria de Hálcion",
  "cygni-alcove": "Enseada de Deriva Cygni",
  "boreal-gap": "Passagem Abrigada Boreal",
  "helios-rim": "Aproximação da Borda Hélios",
};

function makeEn(): PathfindingLabels {
  const sectorName = (key: string, legIndex: number, fallback?: string) => {
    const base = SECTORS_EN[key];
    return base ? `${base} · Leg #${legIndex}` : (fallback || `Sector · Leg #${legIndex}`);
  };
  const branchTitle = (kind: BranchKind) => {
    switch (kind) {
      case "base-corridor":
        return "Standard Navigation Corridor";
      case "fast-drift":
        return "Direct Gravity Drift";
      case "scout-bypass":
        return "Charted Slipstream Bypass (Scout Post 08)";
    }
  };
  return {
    title: "Route scouting & course forks",
    subtitle:
      "Compare ETA ranges, hazards, and possible findings ahead of each fork. Confirmed courses progress in real active flight time (103 km/s) and reach distinct sectors.",
    refresh: "Refresh",
    loading: "Loading route scouting console…",
    retry: "Retry",
    pausedNotice: "Company is paused: active flight progress, scouting sweeps, and course changes are frozen.",
    readOnlyOwnerNotice: "Only the captain (owner) can assign scouts or commit a fork decision.",
    noScoutsNotice:
      "No hired agents yet. You can still navigate the base corridor manually, or hire a scout in Crew to narrow uncertainty.",
    departedScoutNotice: (id) =>
      `Assigned scout (${id}) is no longer in Crew. Reassign an active scout to run sweeps; the base route remains passable.`,
    postLostBanner:
      "Scout Post (module 08) is offline — the extra bypass branch is locked, but the base corridor remains fully passable.",
    phaseBadge: (phase, paused) => {
      if (phase === "in-transit") return paused ? "In transit · paused" : "In transit";
      return "At course fork";
    },
    forkBadge: (index) => `Fork #${index}`,
    sectorName,
    branchTitle,
    branchKindLabel: (kind) => {
      switch (kind) {
        case "base-corridor":
          return "Base corridor";
        case "fast-drift":
          return "Fast drift";
        case "scout-bypass":
          return "Scout bypass";
      }
    },
    branchHazardSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Unscouted corridor: baseline beacon chart only; micro-debris density unverified.";
        if (confidence === "partial")
          return "Bridge sweep confirms low debris profile; outer shadow pockets remain partially obscured.";
        return "Verified low hazard: clear lane confirmed by Scout Post (08) telemetry.";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Unverified short-cut across ridge shear: dust squalls or thermal spikes possible.";
        if (confidence === "partial")
          return "Bridge sweep detected elevated particulate shear; hull shielding advisable.";
        return "Verified elevated debris stream with mapped safe slip-windows.";
      }
      if (!available)
        return "Locked: requires dedicated Scout Post (module 08) to chart hidden slipstream vectors ahead of the fork.";
      if (confidence === "verified")
        return "Scout Post (08) plotted sheltered flank: moderate cross-current, avoids main ridge debris.";
      return "Extra branch detected by Scout Post (08) optics, but scout sweep has not yet verified hazards.";
    },
    branchFindingsSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Uncertain: no scout sweep yet; possible routine salvage markers along main lane.";
        if (confidence === "partial")
          return "Possible minor beacon cache (unconfirmed until close pass).";
        return "Probable drift marker with minor hull plating salvage (possible, not guaranteed).";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Unknown: dense belt could hide ore pockets or nothing at all.";
        if (confidence === "partial")
          return "Possible high-yield mineral fragment cluster (probability moderate, unconfirmed).";
        return "Mapped metallic shard field — likely salvageable components (subject to transit window).";
      }
      if (!available)
        return "Uncharted: potential quiet-sector caches cannot be resolved from shared bridge sensors.";
      if (confidence === "verified")
        return "Likely derelict relay pod & survey telemetry cache (possible bonus find on approach).";
      return "Weak anomaly signature detected — send assigned scout to verify possible findings.";
    },
    branchUncertaintyNote: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Incomplete intel (wide ETA spread, hazard level unverified). Assign a scout or proceed cautiously on base corridor.";
        if (confidence === "partial")
          return "Partial intel from shared bridge sensors (±3–4 min margin). Build Scout Post (08) for deep-range confirmation.";
        return null;
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "High uncertainty: fast estimate could stretch by +14 min if debris forces evasive burns.";
        if (confidence === "partial")
          return "Partial intel: ridge far-side cannot be resolved without Scout Post (08).";
        return "Small ±2 min variance remains due to active drift turbulence.";
      }
      if (!available)
        return "Unavailable without Scout Post (08). Base corridor remains fully passable.";
      if (confidence === "verified") return null;
      return "Scout Post (08) revealed this branch early, but intel is still incomplete until scout sweep completes.";
    },
    scoutReportSummary: (scoutName, sector, withPost) =>
      withPost
        ? `${scoutName} completed Scout Post (08) deep sweep of ${sector}: all 3 route branches mapped including slipstream bypass; awaiting captain's course decision.`
        : `${scoutName} completed bridge sensor sweep of ${sector}: narrowed ETA/hazard ranges on base and drift lanes (uncertainty remains; Scout Post 08 needed for bypass branch).`,
    logKindLabel: (kind) => {
      switch (kind) {
        case "scout":
          return "Scout";
        case "scout-run":
          return "Sweep";
        case "decision":
          return "Course";
        case "leg-arrived":
          return "Arrived";
        case "post-online":
          return "Post 08 online";
        case "post-lost":
          return "Post 08 lost";
        default:
          return kind;
      }
    },
    logSummary: (entry) => {
      const m = entry.meta;
      if (!m) return entry.summary;
      if (entry.kind === "scout") {
        const name = typeof m.scoutName === "string" ? m.scoutName : null;
        return name
          ? `Route scout assigned: ${name}`
          : "Route scout unassigned (manual bridge navigation only)";
      }
      if (entry.kind === "scout-run") {
        const name = String(m.scoutName ?? "");
        const sec = sectorName(String(m.sectorKey ?? ""), Number(m.legIndex ?? 1));
        return m.withScoutPost
          ? `${name} completed verified sweep of ${sec} (Scout Post 08)`
          : `${name} completed partial bridge sweep of ${sec}`;
      }
      if (entry.kind === "decision") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("en-US");
        const fb = m.wasBaseFallback ? " · base fallback after Scout Post 08 loss" : "";
        return `Course set: ${br} → ${dest} (${mins} min active flight · ${km} km at 103 km/s${fb})`;
      }
      if (entry.kind === "leg-arrived") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("en-US");
        return `Arrived at ${dest} via ${br} (${mins} min active flight · ${km} km at 103 km/s)`;
      }
      return entry.summary;
    },
    transitCardTitle: "Active course in progress",
    transitRouteLabel: (origin, dest) => `${origin} → ${dest}`,
    transitRemainingLabel: "Remaining active flight",
    transitDistanceLabel: "Distance covered",
    transitSpeedLabel: "Ship speed",
    transitPausedHint: "Flight clock is paused — remaining time and distance are frozen until Play resumes.",
    transitLockedHint: (dest) =>
      `Next course fork (${dest}) unlocks automatically once active flight covers this leg. Skipping forks mid-transit is blocked.`,
    transitPostLostHint:
      "Scout Post (08) went offline during transit: this leg remains safe to complete, and the base corridor will be open on arrival.",
    scoutCardTitle: "Scout assignment & sensors",
    modeSharedBridge: "Shared bridge sensors",
    modeScoutPost: "Dedicated Scout Post (08)",
    postOfflineHint:
      "Scout Post (module 08) is not built yet. Bridge sensors cover base & fast lanes with higher uncertainty.",
    postOnlineHint:
      "Scout Post (module 08) is online: extra bypass branch is visible ahead of forks with deep-range verification.",
    scoutSelectLabel: "Route scout",
    unassignedScout: "Unassigned (bridge manual)",
    departedScout: (id) => `Departed agent (${id})`,
    assignScoutButton: "Assign scout",
    runScoutButton: "Send scout sweep",
    scoutingBusy: "Scouting…",
    forkCardTitle: "Current sector & route log",
    statAvailable: "Open branches",
    statDistance: "Route distance",
    statConfidence: "Intel level",
    tabFork: "Course & fork",
    tabHistory: (n) => `Decision log (${n})`,
    tabLog: (n) => `Events (${n})`,
    confidenceLabel: (c) => {
      switch (c) {
        case "incomplete":
          return "Incomplete intel";
        case "partial":
          return "Partial intel";
        case "verified":
          return "Verified intel";
      }
    },
    hazardLabel: (h) => {
      switch (h) {
        case "unknown":
          return "Unknown hazard";
        case "low":
          return "Low hazard";
        case "moderate":
          return "Moderate hazard";
        case "elevated":
          return "Elevated hazard";
      }
    },
    etaText: (eta) =>
      eta.exactMinutes != null
        ? `${eta.exactMinutes} min (verified)`
        : `${eta.minMinutes}–${eta.maxMinutes} min (uncertain)`,
    durationMinutes: (ms) => `${Math.round(ms / 60_000)} min`,
    distanceKm: (km) => `${km.toLocaleString("en-US")} km`,
    speedKmPerSec: (speed) => `${speed} km/s`,
    baseRouteBadge: "Base route · always passable",
    extraBranchBadge: "Scout Post (08) branch",
    lockedPostBadge: "Requires Scout Post (08)",
    uncertainBadge: "Uncertain",
    metricDestination: "Next fork sector",
    metricEta: "Active flight ETA",
    metricHazards: "Hazards",
    metricFindings: "Possible findings",
    reportBy: (name) => `Scouted by ${name}`,
    inboxDeliveredBadge: (lid) => `Scout inbox: ${lid}`,
    deduplicatedBadge: "Deduplicated",
    captainDecisionTitle: "Captain's final fork decision",
    captainNoteLabel: "Captain's log note (optional)",
    captainNotePlaceholder: "Reason for course choice or risk note…",
    selectBranchButton: "Select branch",
    selectedBranchBadge: "Selected",
    commitDecisionButton: (title) => `Set course: ${title}`,
    lockedBranchHint:
      "This branch requires Scout Post (module 08). Choose the base corridor or fast drift instead.",
    captainOnlyDecisionHint: "Final route selection is reserved for the captain.",
    scoutSavedNotice: "Route scout assignment updated.",
    scoutCompleteNotice: "Scout brief delivered to inbox and fork comparison updated.",
    decisionCommittedNotice: (title, dest) =>
      `Course engaged on «${title}» toward ${dest}. Tracking active flight progress.`,
    emptyHistory: "No fork decisions committed yet.",
    emptyLog: "No pathfinding events logged yet.",
    statusInTransit: "In transit",
    statusArrived: "Arrived",
    baseFallbackBadge: "Base fallback after post loss",
    decidedBy: (name) => `Decided by ${name}`,
    scoutedBy: (name) => `Scout: ${name}`,
  };
}

function makeRu(): PathfindingLabels {
  const sectorName = (key: string, legIndex: number, fallback?: string) => {
    const base = SECTORS_RU[key];
    return base ? `${base} · Этап №${legIndex}` : (fallback || `Сектор · Этап №${legIndex}`);
  };
  const branchTitle = (kind: BranchKind) => {
    switch (kind) {
      case "base-corridor":
        return "Стандартный навигационный коридор";
      case "fast-drift":
        return "Прямой гравитационный дрейф";
      case "scout-bypass":
        return "Обход по слипстриму (пост разведки 08)";
    }
  };
  return {
    title: "Разведка маршрута и развилки",
    subtitle:
      "Перед развилкой разведчик сравнивает время пути, угрозы и возможные находки. Утверждённый курс проходит по реальному времени активного полёта (103 км/с) и ведёт к разным секторам.",
    refresh: "Обновить",
    loading: "Загрузка разведки маршрута…",
    retry: "Повторить",
    pausedNotice: "Компания на паузе: ход полёта, вылеты разведки и смена курса заморожены.",
    readOnlyOwnerNotice: "Назначать разведчика и утверждать ветку курса может только капитан (владелец).",
    noScoutsNotice:
      "Нанятых агентов пока нет. Базовый маршрут можно пройти вручную, либо наймите разведчика в «Экипаже», чтобы сузить неопределённость.",
    departedScoutNotice: (id) =>
      `Назначенный разведчик (${id}) уволен из экипажа. Переназначьте сотрудника для разведки; базовый коридор остаётся проходимым.`,
    postLostBanner:
      "Пост разведки (отсек 08) потерян — дополнительная ветка закрыта, но базовый маршрут полностью проходим.",
    phaseBadge: (phase, paused) => {
      if (phase === "in-transit") return paused ? "В полёте · пауза" : "На курсе (в пути)";
      return "Перед развилкой";
    },
    forkBadge: (index) => `Развилка №${index}`,
    sectorName,
    branchTitle,
    branchKindLabel: (kind) => {
      switch (kind) {
        case "base-corridor":
          return "Базовый коридор";
        case "fast-drift":
          return "Быстрый дрейф";
        case "scout-bypass":
          return "Обход разведки";
      }
    },
    branchHazardSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Неразведанный коридор: только базовая карта маяков; плотность микрообломков не проверена.";
        if (confidence === "partial")
          return "Сканирование с мостика подтверждает низкий риск обломков; внешние теневые карманы просматриваются частично.";
        return "Подтверждённый низкий риск: чистая полоса подтверждена телеметрией поста разведки (08).";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Непроверенный срез через сдвиговый хребет: возможны пылевые шквалы и тепловые всплески.";
        if (confidence === "partial")
          return "Сенсоры мостика выявили повышенный поток частиц; рекомендуется усиленный контроль обшивки.";
        return "Подтверждённый повышенный поток обломков с размеченными безопасными окнами прохода.";
      }
      if (!available)
        return "Заблокировано: нужен выделенный пост разведки (отсек 08), чтобы заранее проложить скрытый обход.";
      if (confidence === "verified")
        return "Пост разведки (08) проложил укрытый фланг: умеренное боковое течение, основной пояс обломков обойдён.";
      return "Оптика поста разведки (08) обнаружила дополнительную ветку, но вылет разведчика ещё не проверил угрозы.";
    },
    branchFindingsSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Неясно: разведка ещё не проводилась; возможны штатные маяки с обломками на основной трассе.";
        if (confidence === "partial")
          return "Возможен небольшой тайник у маяка (не подтверждено до сближения).";
        return "Вероятен дрейфующий маяк с фрагментами обшивки (возможная находка, без гарантии).";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Неизвестно: плотный пояс может скрывать рудные скопления или оказаться пустым.";
        if (confidence === "partial")
          return "Возможно скопление богатых минеральных фрагментов (умеренная вероятность, не подтверждено).";
        return "Размеченное поле металлических обломков — вероятны пригодные детали (зависит от окна прохода).";
      }
      if (!available)
        return "Не нанесено на карту: возможные находки тихого сектора недоступны с общих сенсоров мостика.";
      if (confidence === "verified")
        return "Вероятна заброшенная капсула ретранслятора и архив телеметрии (возможная дополнительная находка).";
      return "Обнаружен слабый сигнал аномалии — отправьте разведчика для проверки возможных находок.";
    },
    branchUncertaintyNote: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Неполные сведения (широкий разброс времени, угрозы не проверены). Назначьте разведчика или идите по базовому коридору осторожно.";
        if (confidence === "partial")
          return "Частичные сведения с общего пульта мостика (погрешность ±3–4 мин). Постройте пост разведки (08) для точной проверки.";
        return null;
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Высокая неопределённость: быстрая ветка может растянуться на +14 мин при манёврах уклонения.";
        if (confidence === "partial")
          return "Частичные сведения: обратная сторона хребта не просматривается без поста разведки (08).";
        return "Сохраняется небольшой разброс ±2 мин из-за активной турбулентности дрейфа.";
      }
      if (!available)
        return "Недоступно без поста разведки (08). Базовый коридор остаётся полностью проходимым.";
      if (confidence === "verified") return null;
      return "Пост разведки (08) открыл ветку заранее, но сведения неполны до вылета разведчика.";
    },
    scoutReportSummary: (scoutName, sector, withPost) =>
      withPost
        ? `${scoutName} завершил(а) глубокую разведку участка «${sector}» с поста 08: нанесены все 3 ветки маршрута включая обход; ожидается решение капитана.`
        : `${scoutName} завершил(а) сканирование участка «${sector}» с мостика: сужены оценки времени и угроз на базовой и быстрой ветках (остаётся неопределённость; для обхода нужен пост разведки 08).`,
    logKindLabel: (kind) => {
      switch (kind) {
        case "scout":
          return "Разведчик";
        case "scout-run":
          return "Разведка";
        case "decision":
          return "Курс";
        case "leg-arrived":
          return "Прибытие";
        case "post-online":
          return "Пост 08 онлайн";
        case "post-lost":
          return "Пост 08 потерян";
        default:
          return kind;
      }
    },
    logSummary: (entry) => {
      if (entry.kind === "post-online") {
        return "Выделенный пост разведки (отсек 08) в строю: дополнительная ветка обхода открывается заранее.";
      }
      if (entry.kind === "post-lost") {
        return "Пост разведки (отсек 08) потерян: дополнительная ветка заблокирована, базовый коридор остаётся проходимым.";
      }
      const m = entry.meta;
      if (!m) return entry.summary;
      if (entry.kind === "scout") {
        const name = typeof m.scoutName === "string" ? m.scoutName : null;
        return name
          ? `Назначен разведчик маршрута: ${name}`
          : "Разведчик снят с поста (ручной курс с мостика)";
      }
      if (entry.kind === "scout-run") {
        const name = String(m.scoutName ?? "");
        const sec = sectorName(String(m.sectorKey ?? ""), Number(m.legIndex ?? 1));
        return m.withScoutPost
          ? `${name} провёл(а) подтверждённую разведку участка «${sec}» (пост 08)`
          : `${name} провёл(а) частичное сканирование участка «${sec}» с мостика`;
      }
      if (entry.kind === "decision") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("ru-RU");
        const fb = m.wasBaseFallback ? " · базовый откат после потери поста 08" : "";
        return `Курс проложен: ${br} → ${dest} (${mins} мин активного полёта · ${km} км на 103 км/с${fb})`;
      }
      if (entry.kind === "leg-arrived") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("ru-RU");
        return `Прибытие в «${dest}» по ветке «${br}» (${mins} мин активного полёта · ${km} км на 103 км/с)`;
      }
      return entry.summary;
    },
    transitCardTitle: "Активный участок курса",
    transitRouteLabel: (origin, dest) => `${origin} → ${dest}`,
    transitRemainingLabel: "Осталось активного полёта",
    transitDistanceLabel: "Пройдено пути",
    transitSpeedLabel: "Скорость корабля",
    transitPausedHint: "Часы полёта на паузе — оставшееся время и дистанция заморожены до возобновления Play.",
    transitLockedHint: (dest) =>
      `Следующая развилка (${dest}) откроется автоматически после прохождения участка. Мгновенный перескок заблокирован.`,
    transitPostLostHint:
      "Отсек «Разведка» (08) потерян в пути: текущий перелёт завершится безопасно, а на следующей развилке будет доступен базовый коридор.",
    scoutCardTitle: "Разведчик и сенсоры",
    modeSharedBridge: "Общий пульт мостика",
    modeScoutPost: "Пост разведки (08)",
    postOfflineHint:
      "Отсек «Разведка» (08) ещё не построен. Сенсоры мостика видят базовую и быструю ветки с повышенной неопределённостью.",
    postOnlineHint:
      "Отсек «Разведка» (08) работает: дополнительная ветка открыта заранее с подтверждёнными разведданными.",
    scoutSelectLabel: "Назначенный разведчик",
    unassignedScout: "Не назначен (ручной курс)",
    departedScout: (id) => `Уволенный агент (${id})`,
    assignScoutButton: "Назначить разведчика",
    runScoutButton: "Отправить на разведку",
    scoutingBusy: "Разведка…",
    forkCardTitle: "Текущий сектор и ход маршрута",
    statAvailable: "Доступно веток",
    statDistance: "Пройдено",
    statConfidence: "Сведения",
    tabFork: "Курс и развилка",
    tabHistory: (n) => `История (${n})`,
    tabLog: (n) => `Журнал (${n})`,
    confidenceLabel: (c) => {
      switch (c) {
        case "incomplete":
          return "Неполные данные";
        case "partial":
          return "Частичные данные";
        case "verified":
          return "Подтверждено";
      }
    },
    hazardLabel: (h) => {
      switch (h) {
        case "unknown":
          return "Угроза неясна";
        case "low":
          return "Низкий риск";
        case "moderate":
          return "Умеренный риск";
        case "elevated":
          return "Повышенный риск";
      }
    },
    etaText: (eta) =>
      eta.exactMinutes != null
        ? `${eta.exactMinutes} мин (подтв.)`
        : `${eta.minMinutes}–${eta.maxMinutes} мин (неопр.)`,
    durationMinutes: (ms) => `${Math.round(ms / 60_000)} мин`,
    distanceKm: (km) => `${km.toLocaleString("ru-RU")} км`,
    speedKmPerSec: (speed) => `${speed} км/с`,
    baseRouteBadge: "Базовый маршрут · всегда проходим",
    extraBranchBadge: "Ветка поста разведки (08)",
    lockedPostBadge: "Нужен пост разведки (08)",
    uncertainBadge: "Неопределённость",
    metricDestination: "Следующий сектор",
    metricEta: "Активный полёт",
    metricHazards: "Угрозы",
    metricFindings: "Возможные находки",
    reportBy: (name) => `Сводка: ${name}`,
    inboxDeliveredBadge: (lid) => `Ящик разведчика: ${lid}`,
    deduplicatedBadge: "Без дубля",
    captainDecisionTitle: "Окончательный выбор капитана",
    captainNoteLabel: "Заметка капитана (необязательно)",
    captainNotePlaceholder: "Причина выбора ветки или пометка о риске…",
    selectBranchButton: "Выбрать ветку",
    selectedBranchBadge: "Выбрано",
    commitDecisionButton: (title) => `Лечь на курс: ${title}`,
    lockedBranchHint:
      "Для этой ветки нужен отсек «Разведка» (08). Выберите базовый коридор или быстрый дрейф.",
    captainOnlyDecisionHint: "Окончательный выбор маршрута остаётся за капитаном.",
    scoutSavedNotice: "Назначение разведчика обновлено.",
    scoutCompleteNotice: "Поручение доставлено разведчику, сводка по развилке обновлена.",
    decisionCommittedNotice: (title, dest) =>
      `Курс проложен: «${title}» → ${dest}. Идёт прохождение участка по активному полёту.`,
    emptyHistory: "Решений по развилкам пока нет.",
    emptyLog: "Событий разведки пока нет.",
    statusInTransit: "В пути",
    statusArrived: "Пройден",
    baseFallbackBadge: "Базовый откат после потери поста",
    decidedBy: (name) => `Утвердил: ${name}`,
    scoutedBy: (name) => `Разведка: ${name}`,
  };
}

function makePt(): PathfindingLabels {
  const sectorName = (key: string, legIndex: number, fallback?: string) => {
    const base = SECTORS_PT[key];
    return base ? `${base} · Trecho nº ${legIndex}` : (fallback || `Setor · Trecho nº ${legIndex}`);
  };
  const branchTitle = (kind: BranchKind) => {
    switch (kind) {
      case "base-corridor":
        return "Corredor padrão de navegação";
      case "fast-drift":
        return "Deriva gravitacional direta";
      case "scout-bypass":
        return "Desvio de fluxo mapeado (Posto 08)";
    }
  };
  return {
    title: "Reconhecimento de rota e bifurcações",
    subtitle:
      "Compare tempo estimado, ameaças e possíveis achados antes de cada bifurcação. O curso escolhido avança no tempo ativo de voo (103 km/s) até setores distintos.",
    refresh: "Atualizar",
    loading: "Carregando reconhecimento de rota…",
    retry: "Tentar novamente",
    pausedNotice: "Empresa pausada: avanço de voo, varreduras e decisões de curso congelados.",
    readOnlyOwnerNotice: "Apenas o capitão (proprietário) pode designar batedores ou confirmar o curso.",
    noScoutsNotice:
      "Nenhum agente contratado ainda. Você pode seguir pelo corredor base manualmente ou contratar um batedor em Tripulação.",
    departedScoutNotice: (id) =>
      `O batedor designado (${id}) saiu da tripulação. Reatribua um agente ativo; o corredor base segue transitável.`,
    postLostBanner:
      "Posto de Reconhecimento (módulo 08) fora do ar — o desvio extra está bloqueado, mas o corredor base permanece transitável.",
    phaseBadge: (phase, paused) => {
      if (phase === "in-transit") return paused ? "Em trânsito · pausado" : "Em trânsito";
      return "Na bifurcação";
    },
    forkBadge: (index) => `Bifurcação nº ${index}`,
    sectorName,
    branchTitle,
    branchKindLabel: (kind) => {
      switch (kind) {
        case "base-corridor":
          return "Corredor base";
        case "fast-drift":
          return "Deriva rápida";
        case "scout-bypass":
          return "Desvio do batedor";
      }
    },
    branchHazardSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Corredor não reconhecido: apenas carta básica de faróis; densidade de microdetritos não verificada.";
        if (confidence === "partial")
          return "Varredura da ponte confirma baixo risco de detritos; bolsões externos seguem parcialmente encobertos.";
        return "Baixo risco confirmado: rota livre validada pela telemetria do Posto de Reconhecimento (08).";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Atalho não verificado pela crista: rajadas de poeira ou picos térmicos são possíveis.";
        if (confidence === "partial")
          return "Sensores da ponte detectaram fluxo elevado de partículas; recomenda-se atenção ao casco.";
        return "Fluxo elevado de detritos confirmado com janelas seguras mapeadas.";
      }
      if (!available)
        return "Bloqueado: requer Posto de Reconhecimento (módulo 08) para mapear o desvio antes da bifurcação.";
      if (confidence === "verified")
        return "Posto (08) traçou flanco protegido: corrente lateral moderada, evitando o cinturão principal.";
      return "Rota extra detectada pela óptica do Posto (08), mas a varredura ainda não verificou ameaças.";
    },
    branchFindingsSummary: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Incerto: sem varredura ainda; possíveis marcadores comuns de sucata na rota principal.";
        if (confidence === "partial")
          return "Possível pequeno depósito próximo ao farol (não confirmado até aproximação).";
        return "Provável marcador à deriva com chapas reaproveitáveis (possível, sem garantia).";
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Desconhecido: o cinturão denso pode conter bolsões minerais ou nada aproveitável.";
        if (confidence === "partial")
          return "Possível aglomerado mineral de alto rendimento (probabilidade moderada, não confirmado).";
        return "Campo metálico mapeado — prováveis componentes aproveitáveis (sujeito à janela de trânsito).";
      }
      if (!available)
        return "Não mapeado: achados potenciais do setor calmo não aparecem nos sensores da ponte.";
      if (confidence === "verified")
        return "Provável cápsula de relé abandonada e registros de telemetria (possível achado extra).";
      return "Assinatura fraca de anomalia detectada — envie o batedor para verificar possíveis achados.";
    },
    branchUncertaintyNote: (kind, confidence, available) => {
      if (kind === "base-corridor") {
        if (confidence === "incomplete")
          return "Dados incompletos (ampla margem de tempo, ameaças não verificadas). Designe um batedor ou siga com cautela pelo corredor base.";
        if (confidence === "partial")
          return "Dados parciais dos sensores da ponte (margem de ±3–4 min). Construa o Posto (08) para confirmação profunda.";
        return null;
      }
      if (kind === "fast-drift") {
        if (confidence === "incomplete")
          return "Alta incerteza: o tempo rápido pode aumentar em até +14 min em caso de desvios.";
        if (confidence === "partial")
          return "Dados parciais: o lado oposto da crista não é visível sem o Posto (08).";
        return "Pequena margem de ±2 min mantida pela turbulência ativa da deriva.";
      }
      if (!available)
        return "Indisponível sem o Posto (08). O corredor base permanece totalmente transitável.";
      if (confidence === "verified") return null;
      return "O Posto (08) revelou esta rota com antecedência, mas os dados seguem incompletos até a varredura.";
    },
    scoutReportSummary: (scoutName, sector, withPost) =>
      withPost
        ? `${scoutName} concluiu a varredura profunda de «${sector}» pelo Posto (08): todas as 3 rotas mapeadas incluindo o desvio; aguardando decisão do capitão.`
        : `${scoutName} concluiu a varredura de «${sector}» pela ponte: margens de tempo e risco reduzidas nas rotas base e direta (incerteza mantida; Posto 08 necessário para o desvio).`,
    logKindLabel: (kind) => {
      switch (kind) {
        case "scout":
          return "Batedor";
        case "scout-run":
          return "Varredura";
        case "decision":
          return "Curso";
        case "leg-arrived":
          return "Chegada";
        case "post-online":
          return "Posto 08 ativo";
        case "post-lost":
          return "Posto 08 perdido";
        default:
          return kind;
      }
    },
    logSummary: (entry) => {
      if (entry.kind === "post-online") {
        return "Posto de Reconhecimento (módulo 08) ativo: rota extra visível antes das bifurcações.";
      }
      if (entry.kind === "post-lost") {
        return "Posto de Reconhecimento (módulo 08) perdido: desvio extra bloqueado, corredor base segue transitável.";
      }
      const m = entry.meta;
      if (!m) return entry.summary;
      if (entry.kind === "scout") {
        const name = typeof m.scoutName === "string" ? m.scoutName : null;
        return name
          ? `Batedor de rota designado: ${name}`
          : "Batedor removido (navegação manual pela ponte)";
      }
      if (entry.kind === "scout-run") {
        const name = String(m.scoutName ?? "");
        const sec = sectorName(String(m.sectorKey ?? ""), Number(m.legIndex ?? 1));
        return m.withScoutPost
          ? `${name} concluiu varredura confirmada de «${sec}» (Posto 08)`
          : `${name} concluiu varredura parcial de «${sec}» pela ponte`;
      }
      if (entry.kind === "decision") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("pt-BR");
        const fb = m.wasBaseFallback ? " · retorno à rota base após perda do Posto 08" : "";
        return `Curso definido: ${br} → ${dest} (${mins} min de voo ativo · ${km} km a 103 km/s${fb})`;
      }
      if (entry.kind === "leg-arrived") {
        const br = branchTitle((m.branchKind as BranchKind) ?? "base-corridor");
        const dest = sectorName(String(m.destinationSectorKey ?? ""), Number(m.destinationLeg ?? 2));
        const mins = Number(m.durationMin ?? 0);
        const km = Number(m.distanceKm ?? 0).toLocaleString("pt-BR");
        return `Chegada a «${dest}» via «${br}» (${mins} min de voo ativo · ${km} km a 103 km/s)`;
      }
      return entry.summary;
    },
    transitCardTitle: "Curso ativo em andamento",
    transitRouteLabel: (origin, dest) => `${origin} → ${dest}`,
    transitRemainingLabel: "Tempo ativo restante",
    transitDistanceLabel: "Distância percorrida",
    transitSpeedLabel: "Velocidade da nave",
    transitPausedHint: "Relógio de voo pausado — tempo restante e distância congelados até retomar Play.",
    transitLockedHint: (dest) =>
      `A próxima bifurcação (${dest}) abre automaticamente ao concluir o trecho. Pular bifurcações em voo é bloqueado.`,
    transitPostLostHint:
      "Posto de Reconhecimento (08) perdido em trânsito: o trecho atual conclui com segurança e o corredor base abrirá na chegada.",
    scoutCardTitle: "Batedor e sensores",
    modeSharedBridge: "Sensores da ponte",
    modeScoutPost: "Posto de Reconhecimento (08)",
    postOfflineHint:
      "Posto de Reconhecimento (08) ainda não construído. Os sensores da ponte cobrem rotas base e direta com maior incerteza.",
    postOnlineHint:
      "Posto de Reconhecimento (08) ativo: rota extra visível antes das bifurcações com confirmação detalhada.",
    scoutSelectLabel: "Batedor de rota",
    unassignedScout: "Sem batedor (manual)",
    departedScout: (id) => `Agente desligado (${id})`,
    assignScoutButton: "Atribuir batedor",
    runScoutButton: "Enviar reconhecimento",
    scoutingBusy: "Reconhecendo…",
    forkCardTitle: "Setor atual e trajeto",
    statAvailable: "Rotas abertas",
    statDistance: "Percorrido",
    statConfidence: "Intel",
    tabFork: "Curso e bifurcação",
    tabHistory: (n) => `Histórico (${n})`,
    tabLog: (n) => `Eventos (${n})`,
    confidenceLabel: (c) => {
      switch (c) {
        case "incomplete":
          return "Dados incompletos";
        case "partial":
          return "Dados parciais";
        case "verified":
          return "Confirmado";
      }
    },
    hazardLabel: (h) => {
      switch (h) {
        case "unknown":
          return "Risco incerto";
        case "low":
          return "Risco baixo";
        case "moderate":
          return "Risco moderado";
        case "elevated":
          return "Risco elevado";
      }
    },
    etaText: (eta) =>
      eta.exactMinutes != null
        ? `${eta.exactMinutes} min (confirm.)`
        : `${eta.minMinutes}–${eta.maxMinutes} min (incerto)`,
    durationMinutes: (ms) => `${Math.round(ms / 60_000)} min`,
    distanceKm: (km) => `${km.toLocaleString("pt-BR")} km`,
    speedKmPerSec: (speed) => `${speed} km/s`,
    baseRouteBadge: "Rota base · sempre transitável",
    extraBranchBadge: "Rota do Posto (08)",
    lockedPostBadge: "Requer Posto (08)",
    uncertainBadge: "Incerteza",
    metricDestination: "Próximo setor",
    metricEta: "Voo ativo",
    metricHazards: "Ameaças",
    metricFindings: "Possíveis achados",
    reportBy: (name) => `Relatório de ${name}`,
    inboxDeliveredBadge: (lid) => `Caixa do batedor: ${lid}`,
    deduplicatedBadge: "Sem duplicidade",
    captainDecisionTitle: "Decisão final do capitão",
    captainNoteLabel: "Nota do capitão (opcional)",
    captainNotePlaceholder: "Motivo da escolha ou observação de risco…",
    selectBranchButton: "Selecionar rota",
    selectedBranchBadge: "Selecionada",
    commitDecisionButton: (title) => `Definir curso: ${title}`,
    lockedBranchHint:
      "Esta rota requer o Posto de Reconhecimento (08). Selecione o corredor base ou a deriva rápida.",
    captainOnlyDecisionHint: "A escolha final do curso pertence ao capitão.",
    scoutSavedNotice: "Batedor de rota atualizado.",
    scoutCompleteNotice: "Ordem entregue na caixa do batedor e comparativo atualizado.",
    decisionCommittedNotice: (title, dest) =>
      `Curso definido em «${title}» rumo a ${dest}. Acompanhando o voo ativo.`,
    emptyHistory: "Nenhuma decisão de bifurcação registrada ainda.",
    emptyLog: "Nenhum evento de reconhecimento registrado ainda.",
    statusInTransit: "Em trânsito",
    statusArrived: "Concluído",
    baseFallbackBadge: "Retorno à rota base após perda do posto",
    decidedBy: (name) => `Decidido por ${name}`,
    scoutedBy: (name) => `Batedor: ${name}`,
  };
}

export const pathfindingCopy: Copy<PathfindingLabels> = {
  en: makeEn(),
  ru: makeRu(),
  "pt-BR": makePt(),
};
