import type { Copy, Language } from "#locale";

const en = {
  title: "Cryo Awakening",
  subtitle:
    "Review sleeping candidates, verify free berths, and confirm awakening at level 1 with fresh memory, neutral relations, and the shared crew handbook.",
  refresh: "Refresh",
  retry: "Retry",
  loading: "Loading cryo awakening dossiers…",
  loadFailed: "Could not load cryo awakening dossiers. Check the connection and try again.",
  pausedNotice: "The ship is paused. Awakening confirmations and handbook edits are suspended until Play resumes.",
  readOnlyNotice: "Only the ship owner can confirm awakening or edit the shared crew handbook.",

  statSleeping: "Sleeping candidates",
  statActive: "Active on board",
  statBerths: "Free berths",
  statHandbook: "Handbook edition",
  berthDetail: "{occupied} / {capacity} berths occupied",
  berthsFullBanner:
    "No free berth available ({occupied} / {capacity}). Build Living Quarters (10) or Crew Quarters (25) in Shipyard before awakening another candidate.",

  emergencyProposalTitle: "Emergency Automation · Tasks Suspended",
  emergencyProposalBody:
    "Zero active crew remain on board. Ship automation has suspended active crew tasks and proposes awakening {name} ({pod}) to restore watch.",
  emergencySuspendedTasksNote: "Saved for continuation on awakening: {count} task(s).",
  emergencyProposeAction: "Review proposed candidate",

  exhaustedTitle: "Crew Exhaustion Outcome",
  exhaustedBody:
    "Zero active crew and zero sleeping cryo pods remain at {km} km. Tasks stay permanently suspended under the crew exhaustion outcome.",
  exhaustedBadge: "Crew exhausted",

  tabCandidates: "Candidates",
  tabHandbook: "Shared Crew Handbook",
  tabOnboarded: "Awakened Log",

  noCandidates: "No sleeping candidates remain in the cryo-archive.",
  selectCandidateHint: "Select a sleeping candidate to inspect their full dossier and confirm awakening.",
  podLabel: "Pod",
  startingProfileTitle: "Starting Profile on Awakening",
  startLevelBadge: "Level 1",
  freshMemoryBadge: "Fresh memory",
  freshRelationsBadge: "Fresh relations",
  handbookAttachedBadge: "Shared handbook ed. {edition}",
  traitsLabel: "Observed traits",
  dossierLabel: "Cryo dossier",
  awakenButton: "Prepare awakening",
  confirmTitle: "Confirm Awakening · {name} ({pod})",
  confirmBody:
    "{name} ({role}) will awaken at level 1 with fresh memory, neutral crew relations, and edition {edition} of the shared crew handbook, occupying 1 berth ({nextOccupied} / {capacity}).",
  confirmButton: "Confirm awakening",
  confirmBusy: "Awakening…",
  cancelButton: "Cancel",
  awakenedFeedback: "{name} ({pod}) awakened at level 1 with shared handbook edition {edition}.",

  handbookIntro:
    "Every newly awakened crew member receives the shared crew handbook automatically at level 1, while keeping a fresh personal memory and clean crew relations.",
  handbookEditionBadge: "Edition {edition}",
  handbookCoreBadge: "Core orientation",
  handbookCustomBadge: "Added by {author}",
  handbookFormTitle: "Add shared crew guidance",
  handbookTitleLabel: "Section title",
  handbookTitlePlaceholder: "e.g. Shift handover checklist",
  handbookBodyLabel: "Guidance text",
  handbookBodyPlaceholder: "Concise ship operating habits for newly awakened crew…",
  handbookAddButton: "Add section",
  handbookAddBusy: "Saving…",
  handbookRemoveButton: "Remove",
  handbookSavedFeedback: "Shared crew handbook updated to edition {edition}.",

  onboardedEmpty: "No cryo candidates have been awakened yet.",
  onboardedMeta: "Pod {pod} · Level {level} · Fresh memory · Neutral relations · Handbook ed. {edition} · Awakened at {km} km by {actor}",
  resolvedEmergencyBadge: "Restored watch",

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

  dossiers: {
    "orbital-botany": "Trained in enclosed crop cycles, seed preservation, and low-light greenhouse recovery.",
    "field-triage": "Experienced in emergency stabilization, cryo-revival monitoring, and trauma triage.",
    "hull-diagnostics": "Specializes in bulkhead seals, pressure diagnostics, and structural load checks.",
    "deep-navigation": "Background in long-range transit plotting, drift correction, and waypoint verification.",
    "closed-loop-chem": "Maintains air scrubbers, water reclamation chemistry, and reagent purity.",
    "core-geology": "Evaluates landing-site substrate stability, ice strata, and mineral sampling.",
    "hydro-systems": "Operates nutrient circulation loops, filtration banks, and thermal regulators.",
    "habitat-design": "Plans modular cabin layouts, berth ergonomics, and safe corridor routing.",
    "signal-relay": "Handles narrow-band telemetry checks, antenna alignment, and beacon diagnostics.",
    "surface-mapping": "Compiles orbital elevation scans and safe touchdown corridor surveys.",
  } as Record<string, string>,

  traits: {
    methodical: "Methodical",
    "calm-under-pressure": "Calm under pressure",
    resourceful: "Resourceful",
    observant: "Observant",
    collaborative: "Collaborative",
    "steady-hands": "Steady hands",
    curious: "Curious",
    pragmatic: "Pragmatic",
  } as Record<string, string>,

  builtinHandbook: {
    "watch-basics": {
      title: "Watch Routine & Handover",
      body: "Verify cabin pressure, log shift observations cleanly, and hand over open tasks before rest.",
    },
    "core-safety": {
      title: "Protected Core & Airlock Discipline",
      body: "Core module 01 anchors the cryo-archive and cannot be detached. Double-check seals before entering maintenance corridors.",
    },
    "cryo-orientation": {
      title: "Post-Cryo Orientation",
      body: "Newly awakened crew begin at level 1 with fresh personal memory and neutral relations. Use this shared handbook to align with ship conventions.",
    },
  } as Record<string, { title: string; body: string }>,

  errors: {
    no_free_berth: "No free berth available. Build Living Quarters (10) or Crew Quarters (25) first.",
    no_sleepers_remaining: "No sleeping candidates remain in cryo stasis.",
    confirmation_required: "Explicit captain confirmation with the matching pod code is required.",
    duplicate_request: "This awakening confirmation was already processed.",
    already_awake: "This candidate is already awake.",
    already_landed: "The ark has already landed; cryo awakening is closed.",
    no_active_crew: "Tasks cannot resume while zero active crew remain on board.",
    paused: "Awakening commands are blocked while the ship is paused.",
    owner_required: "Only the ship owner can confirm awakening or edit the handbook.",
    unauthorized: "Sign in to manage cryo awakening.",
    revision_conflict: "State changed concurrently. Data refreshed — try again.",
    handbook_full: "The shared crew handbook has reached its maximum size.",
    handbook_builtin_locked: "Core orientation sections cannot be removed.",
    invalid_handbook_entry: "Provide both a section title and guidance text.",
    generic: "Awakening command failed. Refresh and try again.",
  } as Record<string, string>,
};

export const awakeningCopy: Copy<typeof en> = {
  en,
  ru: {
    title: "Пробуждение из криокапсулы",
    subtitle:
      "Осмотрите досье спящих кандидатов, проверьте свободные койки и подтвердите пробуждение с 1-го уровня — с чистой памятью, нейтральными отношениями и общим учебником команды.",
    refresh: "Обновить",
    retry: "Повторить",
    loading: "Загрузка досье криокапсул…",
    loadFailed: "Не удалось загрузить данные пробуждения. Проверьте соединение и повторите.",
    pausedNotice: "Корабль на паузе. Подтверждение пробуждения и правка учебника недоступны до возобновления полёта.",
    readOnlyNotice: "Только владелец корабля может подтверждать пробуждение и редактировать общий учебник.",

    statSleeping: "Спящих кандидатов",
    statActive: "Активны на борту",
    statBerths: "Свободных коек",
    statHandbook: "Редакция учебника",
    berthDetail: "Занято {occupied} из {capacity} коек",
    berthsFullBanner:
      "Свободных коек нет ({occupied} из {capacity}). Постройте Жилой блок (10) или Каюты экипажа (25) в Верфи перед новым пробуждением.",

    emergencyProposalTitle: "Аварийная автоматика · Задания приостановлены",
    emergencyProposalBody:
      "На борту не осталось активных людей. Автоматика приостановила игровые задания экипажа и предлагает пробудить кандидата {name} ({pod}) для восстановления вахты.",
    emergencySuspendedTasksNote: "Сохранено для продолжения после пробуждения: {count} зад.",
    emergencyProposeAction: "Перейти к предложенному кандидату",

    exhaustedTitle: "Исход исчерпания экипажа",
    exhaustedBody:
      "На отметке {km} км на борту не осталось ни активных людей, ни спящих капсул. Задания остановлены по исходу исчерпания экипажа.",
    exhaustedBadge: "Экипаж исчерпан",

    tabCandidates: "Кандидаты",
    tabHandbook: "Общий учебник команды",
    tabOnboarded: "Журнал пробуждений",

    noCandidates: "Спящих кандидатов в криоархиве не осталось.",
    selectCandidateHint: "Выберите спящего кандидата, чтобы открыть полное досье и подтвердить пробуждение.",
    podLabel: "Капсула",
    startingProfileTitle: "Стартовый профиль после пробуждения",
    startLevelBadge: "Уровень 1",
    freshMemoryBadge: "Чистая память",
    freshRelationsBadge: "Новые отношения",
    handbookAttachedBadge: "Общий учебник ред. {edition}",
    traitsLabel: "Отмеченные качества",
    dossierLabel: "Досье криоархива",
    awakenButton: "Подготовить пробуждение",
    confirmTitle: "Подтвердить пробуждение · {name} ({pod})",
    confirmBody:
      "{name} ({role}) проснётся на 1-м уровне с чистой памятью, нейтральными отношениями и общим учебником ред. {edition}, заняв 1 койку ({nextOccupied} из {capacity}).",
    confirmButton: "Подтвердить пробуждение",
    confirmBusy: "Пробуждение…",
    cancelButton: "Отмена",
    awakenedFeedback: "{name} ({pod}) пробуждён(а) на 1-м уровне с общим учебником ред. {edition}.",

    handbookIntro:
      "Каждый новый пробуждённый участник автоматически получает общий учебник команды на 1-м уровне, сохраняя чистую личную память и нейтральные отношения.",
    handbookEditionBadge: "Редакция {edition}",
    handbookCoreBadge: "Базовый раздел",
    handbookCustomBadge: "Добавил(а): {author}",
    handbookFormTitle: "Добавить раздел в общий учебник",
    handbookTitleLabel: "Заголовок раздела",
    handbookTitlePlaceholder: "Например: Порядок передачи вахты",
    handbookBodyLabel: "Текст памятки",
    handbookBodyPlaceholder: "Короткие рабочие правила корабля для вновь пробуждённых…",
    handbookAddButton: "Добавить раздел",
    handbookAddBusy: "Сохранение…",
    handbookRemoveButton: "Удалить",
    handbookSavedFeedback: "Общий учебник команды обновлён до редакции {edition}.",

    onboardedEmpty: "Пробуждений из криокапсул пока не проводилось.",
    onboardedMeta: "Капсула {pod} · Уровень {level} · Чистая память · Нейтральные отношения · Учебник ред. {edition} · На {km} км ({actor})",
    resolvedEmergencyBadge: "Вахта восстановлена",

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

    dossiers: {
      "orbital-botany": "Опыт замкнутого цикла растений, хранения семян и восстановления оранжереи при слабом освещении.",
      "field-triage": "Специализация на неотложной стабилизации, контроле выхода из криосна и полевой медицине.",
      "hull-diagnostics": "Диагностика герметичности переборок, контроля давления и силовых узлов корпуса.",
      "deep-navigation": "Прокладка дальних переходов, коррекция дрейфа и сверка маршрутных ориентиров.",
      "closed-loop-chem": "Обслуживание скрубберов воздуха, регенерации воды и чистоты реагентов.",
      "core-geology": "Оценка грунта площадки высадки, ледовых слоёв и отбора минеральных проб.",
      "hydro-systems": "Работа с контурами питательных растворов, фильтрацией и терморегуляцией.",
      "habitat-design": "Планировка модульных отсеков, эргономики коек и безопасных переходов.",
      "signal-relay": "Проверка узкополосной телеметрии, юстировка антенн и диагностика маяков.",
      "surface-mapping": "Сборка орбитальных карт высот и выбор безопасного коридора посадки.",
    },

    traits: {
      methodical: "Методичность",
      "calm-under-pressure": "Спокойствие в кризисе",
      resourceful: "Находчивость",
      observant: "Наблюдательность",
      collaborative: "Командность",
      "steady-hands": "Твёрдая рука",
      curious: "Любознательность",
      pragmatic: "Прагматичность",
    },

    builtinHandbook: {
      "watch-basics": {
        title: "Распорядок и передача вахты",
        body: "Проверяйте давление в отсеках, фиксируйте наблюдения смены и передавайте открытые дела перед отдыхом.",
      },
      "core-safety": {
        title: "Защищённое ядро и дисциплина шлюзов",
        body: "Модуль 01 удерживает криоархив и не подлежит отсоединению. Перед входом в сервисные переходы проверяйте герметичность.",
      },
      "cryo-orientation": {
        title: "Адаптация после криосна",
        body: "Новый участник начинает с 1-го уровня, чистой личной памяти и нейтральных отношений. Общий учебник помогает быстро войти в строй.",
      },
    },

    errors: {
      no_free_berth: "Свободных коек нет. Сначала постройте Жилой блок (10) или Каюты экипажа (25).",
      no_sleepers_remaining: "Спящих кандидатов в криоархиве больше нет.",
      confirmation_required: "Требуется явное подтверждение капитана с кодом капсулы.",
      duplicate_request: "Это подтверждение пробуждения уже обработано.",
      already_awake: "Этот кандидат уже пробуждён.",
      already_landed: "Ковчег уже совершил высадку; пробуждение закрыто.",
      no_active_crew: "Нельзя возобновить задания, пока на борту нет активных людей.",
      paused: "Команды пробуждения заблокированы, пока корабль на паузе.",
      owner_required: "Только владелец корабля может подтверждать пробуждение и править учебник.",
      unauthorized: "Войдите в систему, чтобы управлять пробуждением.",
      revision_conflict: "Состояние обновилось параллельно. Данные обновлены — повторите действие.",
      handbook_full: "Достигнут предел разделов общего учебника команды.",
      handbook_builtin_locked: "Базовые разделы учебника нельзя удалить.",
      invalid_handbook_entry: "Заполните заголовок и текст раздела учебника.",
      generic: "Не удалось выполнить команду пробуждения. Обновите данные и повторите.",
    },
  },
  "pt-BR": {
    title: "Despertar Criogênico",
    subtitle:
      "Analise o dossiê dos candidatos adormecidos, confira os beliches livres e confirme o despertar no nível 1 com memória limpa, relações neutras e o manual compartilhado da tripulação.",
    refresh: "Atualizar",
    retry: "Tentar novamente",
    loading: "Carregando dossiês criogênicos…",
    loadFailed: "Não foi possível carregar os dados de despertar. Verifique a conexão e tente novamente.",
    pausedNotice: "A nave está em pausa. Confirmações de despertar e edições do manual ficam suspensas até retomar o voo.",
    readOnlyNotice: "Somente o proprietário da nave pode confirmar despertares ou editar o manual compartilhado.",

    statSleeping: "Candidatos adormecidos",
    statActive: "Ativos a bordo",
    statBerths: "Beliches livres",
    statHandbook: "Edição do manual",
    berthDetail: "{occupied} / {capacity} beliches ocupados",
    berthsFullBanner:
      "Sem beliches livres ({occupied} / {capacity}). Construa o Bloco Residencial (10) ou Cabines da Tripulação (25) no Estaleiro antes de despertar outro candidato.",

    emergencyProposalTitle: "Automação de Emergência · Tarefas Suspensas",
    emergencyProposalBody:
      "Não restam tripulantes ativos a bordo. A automação suspendeu as tarefas da tripulação e propõe despertar {name} ({pod}) para restaurar o turno.",
    emergencySuspendedTasksNote: "Salvas para continuidade ao despertar: {count} tarefa(s).",
    emergencyProposeAction: "Abrir candidato proposto",

    exhaustedTitle: "Desfecho de Esgotamento da Tripulação",
    exhaustedBody:
      "Aos {km} km não restam tripulantes ativos nem cápsulas adormecidas. As tarefas permanecem suspensas sob o desfecho de esgotamento da tripulação.",
    exhaustedBadge: "Tripulação esgotada",

    tabCandidates: "Candidatos",
    tabHandbook: "Manual Compartilhado",
    tabOnboarded: "Registro de Despertares",

    noCandidates: "Não restam candidatos adormecidos no crioarquivo.",
    selectCandidateHint: "Selecione um candidato adormecido para ver o dossiê completo e confirmar o despertar.",
    podLabel: "Cápsula",
    startingProfileTitle: "Perfil Inicial ao Despertar",
    startLevelBadge: "Nível 1",
    freshMemoryBadge: "Memória limpa",
    freshRelationsBadge: "Relações neutras",
    handbookAttachedBadge: "Manual compartilhado ed. {edition}",
    traitsLabel: "Traços observados",
    dossierLabel: "Dossiê criogênico",
    awakenButton: "Preparar despertar",
    confirmTitle: "Confirmar Despertar · {name} ({pod})",
    confirmBody:
      "{name} ({role}) despertará no nível 1 com memória limpa, relações neutras e a edição {edition} do manual compartilhado, ocupando 1 beliche ({nextOccupied} / {capacity}).",
    confirmButton: "Confirmar despertar",
    confirmBusy: "Despertando…",
    cancelButton: "Cancelar",
    awakenedFeedback: "{name} ({pod}) desperto(a) no nível 1 com o manual compartilhado edição {edition}.",

    handbookIntro:
      "Cada novo tripulante desperto recebe automaticamente o manual compartilhado no nível 1, mantendo memória pessoal limpa e relações neutras.",
    handbookEditionBadge: "Edição {edition}",
    handbookCoreBadge: "Orientação base",
    handbookCustomBadge: "Adicionado por {author}",
    handbookFormTitle: "Adicionar orientação compartilhada",
    handbookTitleLabel: "Título da seção",
    handbookTitlePlaceholder: "Ex.: Checklist de troca de turno",
    handbookBodyLabel: "Texto da orientação",
    handbookBodyPlaceholder: "Práticas concisas da nave para tripulantes recém-despertos…",
    handbookAddButton: "Adicionar seção",
    handbookAddBusy: "Salvando…",
    handbookRemoveButton: "Remover",
    handbookSavedFeedback: "Manual compartilhado atualizado para a edição {edition}.",

    onboardedEmpty: "Nenhum candidato criogênico foi desperto ainda.",
    onboardedMeta: "Cápsula {pod} · Nível {level} · Memória limpa · Relações neutras · Manual ed. {edition} · Aos {km} km por {actor}",
    resolvedEmergencyBadge: "Turno restaurado",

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

    dossiers: {
      "orbital-botany": "Treinamento em ciclos fechados de cultivo, conservação de sementes e recuperação de estufas.",
      "field-triage": "Experiência em estabilização de emergência, monitoramento pós-criogenia e triagem clínica.",
      "hull-diagnostics": "Especialista em vedações de anteparas, diagnósticos de pressão e integridade estrutural.",
      "deep-navigation": "Experiência em traçado de longas travessias, correção de deriva e verificação de marcos.",
      "closed-loop-chem": "Mantém depuradores de ar, recuperação de água e controle químico de reagentes.",
      "core-geology": "Avalia estabilidade do solo no local de pouso, camadas de gelo e amostras minerais.",
      "hydro-systems": "Opera circuitos de nutrientes, bancos de filtragem e reguladores térmicos.",
      "habitat-design": "Planeja módulos habitáveis, ergonomia de beliches e rotas seguras entre compartimentos.",
      "signal-relay": "Executa diagnósticos de telemetria em banda estreita, alinhamento de antenas e balizas.",
      "surface-mapping": "Compila varreduras orbitais de relevo e corredores seguros de aterrissagem.",
    },

    traits: {
      methodical: "Metódico",
      "calm-under-pressure": "Calmo sob pressão",
      resourceful: "Engenhoso",
      observant: "Observador",
      collaborative: "Colaborativo",
      "steady-hands": "Mãos firmes",
      curious: "Curioso",
      pragmatic: "Pragmático",
    },

    builtinHandbook: {
      "watch-basics": {
        title: "Rotina e Troca de Turno",
        body: "Verifique a pressão das cabines, registre observações do turno e repasse tarefas abertas antes do descanso.",
      },
      "core-safety": {
        title: "Núcleo Protegido e Disciplina de Eclusas",
        body: "O módulo 01 ancora o crioarquivo e não pode ser removido. Confira a vedação antes de entrar em corredores técnicos.",
      },
      "cryo-orientation": {
        title: "Orientação Pós-Criogenia",
        body: "Recém-despertos começam no nível 1 com memória pessoal limpa e relações neutras. Use este manual compartilhado para alinhar rotinas.",
      },
    },

    errors: {
      no_free_berth: "Não há beliche livre. Construa o Bloco Residencial (10) ou Cabines da Tripulação (25) primeiro.",
      no_sleepers_remaining: "Não restam candidatos adormecidos em criogenia.",
      confirmation_required: "É necessária confirmação explícita do capitão com o código da cápsula.",
      duplicate_request: "Esta confirmação de despertar já foi processada.",
      already_awake: "Este candidato já está desperto.",
      already_landed: "A arca já pousou; o despertar criogênico foi encerrado.",
      no_active_crew: "Não é possível retomar tarefas sem tripulantes ativos a bordo.",
      paused: "Os comandos de despertar ficam bloqueados enquanto a nave está em pausa.",
      owner_required: "Somente o proprietário da nave pode confirmar despertares ou editar o manual.",
      unauthorized: "Faça login para gerenciar o despertar criogênico.",
      revision_conflict: "O estado mudou em paralelo. Dados atualizados — tente novamente.",
      handbook_full: "O manual compartilhado atingiu o limite máximo de seções.",
      handbook_builtin_locked: "As seções base de orientação não podem ser removidas.",
      invalid_handbook_entry: "Informe título e texto para a seção do manual.",
      generic: "Falha no comando de despertar. Atualize e tente novamente.",
    },
  },
};

export type AwakeningCopy = typeof en;

export function fillTemplate(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => String(vars[key] ?? ""));
}

export function formatNumber(value: number, language: Language): string {
  const locale = language === "ru" ? "ru-RU" : language === "pt-BR" ? "pt-BR" : "en-US";
  return new Intl.NumberFormat(locale).format(value);
}

export function roleName(copy: AwakeningCopy, key: string): string {
  return copy.roles[key] ?? key;
}

export function dossierText(copy: AwakeningCopy, key: string): string {
  return copy.dossiers[key] ?? key;
}

export function traitName(copy: AwakeningCopy, key: string): string {
  return copy.traits[key] ?? key;
}

export function errorMessage(copy: AwakeningCopy, code?: string): string {
  if (code) {
    const matched = copy.errors[code];
    if (matched) return matched;
  }
  return copy.errors.generic ?? "Awakening command failed.";
}
