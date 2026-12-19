import type { Copy } from "#locale";
import type { BlockKind } from "./client";

export type SkillsCopy = {
  heading: string;
  subtitle: string;
  loading: string;
  loadError: string;
  retry: string;
  reloadLatest: string;
  conflictNotice: string;
  pausedNotice: string;
  readOnlyNotice: string;
  searchPlaceholder: string;
  agentFilter: string;
  allCrew: string;
  unassignedTemplate: string;
  departedAgent: string;
  firstOfficerLabel: string;
  noAgentsNotice: string;
  promptNoAgents: string;
  promptError: string;
  newSkill: string;
  fromTemplate: string;
  chooseTemplate: string;
  tabSkills: string;
  tabCatalog: string;
  tabPrompt: string;
  emptySkills: string;
  emptyCatalog: string;
  builtInBadge: string;
  enabledBadge: string;
  disabledBadge: string;
  toggleOn: string;
  toggleOff: string;
  edit: string;
  remove: string;
  useBlock: string;
  kindLabel: Record<BlockKind, string>;
  builderTitleNew: string;
  builderTitleEdit: string;
  skillName: string;
  skillNamePlaceholder: string;
  skillDesc: string;
  skillDescPlaceholder: string;
  assignAgent: string;
  skillEnabled: string;
  signalSlot: string;
  conditionSlot: string;
  actionSlot: string;
  constraintsSlot: string;
  thresholdLabel: string;
  blockActive: string;
  instructionBlocksTitle: string;
  addInstructionBlock: string;
  instructionTitlePlaceholder: string;
  instructionTextPlaceholder: string;
  customInstructionLabel: string;
  customInstructionPlaceholder: string;
  saveSkill: string;
  saving: string;
  cancelEdit: string;
  savedNotice: string;
  deletedNotice: string;
  promptHeading: string;
  promptHint: string;
  promptEmpty: string;
  promptIncludedCount: (n: number) => string;
  promptExcludedCount: (n: number) => string;
  simulatorHeading: string;
  simulatorHint: string;
  simSignal: string;
  simSeverity: string;
  simOverdueDays: string;
  simBlockedCount: string;
  simMaterials: string;
  simRequestedItems: string;
  simContextNote: string;
  simContextPlaceholder: string;
  simPaused: string;
  simGoalConfirmed: string;
  simHasEvidence: string;
  runCheck: string;
  runningCheck: string;
  statusLabel: Record<"proposed" | "skipped" | "blocked", string>;
  proposalLabel: string;
  explanationLabel: string;
  fingerprintLabel: string;
  captainApprovalBadge: string;
  rosterLockedBadge: string;
  stepPassed: string;
  stepFailed: string;
  stepDisabled: string;
  genericError: string;
  validationConstraint: string;
  foreignGameHint: string;
};

export const copy: Copy<SkillsCopy> = {
  en: {
    heading: "Skill blocks",
    subtitle: "Compose deterministic skills from game signals, conditions, actions, and constraints.",
    loading: "Loading skill blocks…",
    loadError: "Could not load skill blocks.",
    retry: "Retry",
    reloadLatest: "Reload latest",
    conflictNotice: "Skills were updated elsewhere. Reload the latest revision before saving.",
    pausedNotice: "Company is paused. Editing skills is disabled; local checks remain available.",
    readOnlyNotice: "Only the captain (owner) can edit skill blocks.",
    searchPlaceholder: "Search skills, blocks, or instructions…",
    agentFilter: "Crew member",
    allCrew: "All crew & templates",
    unassignedTemplate: "Unassigned template",
    departedAgent: "Departed agent",
    firstOfficerLabel: "First Officer",
    noAgentsNotice: "No hired agents yet. Saved skills stay as templates until you connect a subscription in Crew and assign an agent.",
    promptNoAgents: "No hired agents yet — connect a subscription in Crew to assign skills and compile live model instructions.",
    promptError: "Could not load compiled model instructions for this agent.",
    newSkill: "New skill",
    fromTemplate: "Template",
    chooseTemplate: "Start from a template…",
    tabSkills: "Skills",
    tabCatalog: "Block catalog",
    tabPrompt: "Model prompt",
    emptySkills: "No skills match this filter.",
    emptyCatalog: "No catalog blocks match your search.",
    builtInBadge: "Starter",
    enabledBadge: "Active",
    disabledBadge: "Off",
    toggleOn: "Enable",
    toggleOff: "Disable",
    edit: "Edit",
    remove: "Delete",
    useBlock: "Use in builder",
    kindLabel: {
      signal: "Signal",
      condition: "Condition",
      action: "Action",
      constraint: "Constraint",
    },
    builderTitleNew: "Compose new skill",
    builderTitleEdit: "Edit skill",
    skillName: "Skill name",
    skillNamePlaceholder: "e.g. Blocker escalation",
    skillDesc: "Short purpose",
    skillDescPlaceholder: "What this skill checks and proposes",
    assignAgent: "Assigned agent",
    skillEnabled: "Skill enabled in model requests",
    signalSlot: "1. Signal",
    conditionSlot: "2. Condition",
    actionSlot: "3. Action",
    constraintsSlot: "4. Constraints (at least one)",
    thresholdLabel: "Threshold",
    blockActive: "Included",
    instructionBlocksTitle: "Named instruction blocks",
    addInstructionBlock: "Add block",
    instructionTitlePlaceholder: "Block title",
    instructionTextPlaceholder: "Separate instruction text sent to the model when enabled",
    customInstructionLabel: "Custom instruction",
    customInstructionPlaceholder: "Optional extra instructions for this skill…",
    saveSkill: "Save skill",
    saving: "Saving…",
    cancelEdit: "Cancel",
    savedNotice: "Skill saved.",
    deletedNotice: "Skill deleted.",
    promptHeading: "Active model request preview",
    promptHint: "Disabled skills and blocks disappear immediately from the compiled request.",
    promptEmpty: "No active blocks for this agent.",
    promptIncludedCount: (n) => `${n} active blocks`,
    promptExcludedCount: (n) => `${n} excluded`,
    simulatorHeading: "Deterministic local check",
    simulatorHint: "Same input always yields the exact same proposal, explanation, and fingerprint.",
    simSignal: "Incoming signal",
    simSeverity: "Severity (1–5)",
    simOverdueDays: "Overdue days",
    simBlockedCount: "Blocked tasks",
    simMaterials: "Ship materials",
    simRequestedItems: "Items per run",
    simContextNote: "Context note",
    simContextPlaceholder: "Optional factual note…",
    simPaused: "Company paused",
    simGoalConfirmed: "Goal already confirmed",
    simHasEvidence: "Verifiable evidence attached",
    runCheck: "Run local check",
    runningCheck: "Checking…",
    statusLabel: {
      proposed: "Proposal ready",
      skipped: "Not triggered",
      blocked: "Blocked by constraint",
    },
    proposalLabel: "Proposal",
    explanationLabel: "Explanation",
    fingerprintLabel: "Deterministic hash",
    captainApprovalBadge: "Captain approval required",
    rosterLockedBadge: "Roster controlled by captain",
    stepPassed: "Pass",
    stepFailed: "Stop",
    stepDisabled: "Off",
    genericError: "Request failed. Check your input and try again.",
    validationConstraint: "Select at least one constraint.",
    foreignGameHint: "Game scope: hornhoof-ship (blocks from foreign games are rejected by the server).",
  },
  ru: {
    heading: "Блоки навыков",
    subtitle: "Собирайте детерминированные навыки из сигналов, условий, действий и ограничений игры.",
    loading: "Загрузка блоков навыков…",
    loadError: "Не удалось загрузить блоки навыков.",
    retry: "Повторить",
    reloadLatest: "Обновить данные",
    conflictNotice: "Навыки изменились в другом окне. Обновите версию перед сохранением.",
    pausedNotice: "Компания на паузе. Редактирование отключено, локальная проверка доступна.",
    readOnlyNotice: "Изменять блоки навыков может только капитан (владелец).",
    searchPlaceholder: "Поиск по навыкам, блокам и инструкциям…",
    agentFilter: "Сотрудник",
    allCrew: "Вся команда и шаблоны",
    unassignedTemplate: "Шаблон без назначения",
    departedAgent: "Сотрудник уволен",
    firstOfficerLabel: "Старпом",
    noAgentsNotice: "Нанятых агентов пока нет. Сохранённые навыки остаются шаблонами, пока вы не подключите подписку в «Экипаже» и не назначите исполнителя.",
    promptNoAgents: "Нанятых агентов пока нет — подключите подписку в «Экипаже», чтобы назначить навыки и собрать живые инструкции для модели.",
    promptError: "Не удалось загрузить собранные инструкции модели для этого сотрудника.",
    newSkill: "Новый навык",
    fromTemplate: "Шаблон",
    chooseTemplate: "Создать из шаблона…",
    tabSkills: "Навыки",
    tabCatalog: "Каталог блоков",
    tabPrompt: "Запрос модели",
    emptySkills: "Подходящих навыков не найдено.",
    emptyCatalog: "Блоки по этому запросу не найдены.",
    builtInBadge: "Стартовый",
    enabledBadge: "Вкл",
    disabledBadge: "Выкл",
    toggleOn: "Включить",
    toggleOff: "Отключить",
    edit: "Изменить",
    remove: "Удалить",
    useBlock: "В конструктор",
    kindLabel: {
      signal: "Сигнал",
      condition: "Условие",
      action: "Действие",
      constraint: "Ограничение",
    },
    builderTitleNew: "Собрать новый навык",
    builderTitleEdit: "Редактировать навык",
    skillName: "Название навыка",
    skillNamePlaceholder: "Например: Эскалация блокировок",
    skillDesc: "Назначение",
    skillDescPlaceholder: "Что проверяет и предлагает этот навык",
    assignAgent: "Назначенный агент",
    skillEnabled: "Включить навык в запросы к модели",
    signalSlot: "1. Сигнал",
    conditionSlot: "2. Условие",
    actionSlot: "3. Действие",
    constraintsSlot: "4. Ограничения (минимум одно)",
    thresholdLabel: "Порог",
    blockActive: "Включён",
    instructionBlocksTitle: "Именованные блоки инструкций",
    addInstructionBlock: "Добавить блок",
    instructionTitlePlaceholder: "Название блока",
    instructionTextPlaceholder: "Отдельный текст инструкции, попадающий в запрос при включении",
    customInstructionLabel: "Собственная инструкция",
    customInstructionPlaceholder: "Дополнительные указания для этого навыка…",
    saveSkill: "Сохранить навык",
    saving: "Сохранение…",
    cancelEdit: "Отмена",
    savedNotice: "Навык сохранён.",
    deletedNotice: "Навык удалён.",
    promptHeading: "Предпросмотр запроса к модели",
    promptHint: "После отключения навык или блок сразу исчезает из запроса к модели.",
    promptEmpty: "Для этого агента нет активных блоков.",
    promptIncludedCount: (n) => `Активных блоков: ${n}`,
    promptExcludedCount: (n) => `Исключено: ${n}`,
    simulatorHeading: "Детерминированная локальная проверка",
    simulatorHint: "На одинаковом входе навык всегда выдаёт одинаковое предложение, объяснение и хеш.",
    simSignal: "Входящий сигнал",
    simSeverity: "Важность (1–5)",
    simOverdueDays: "Дней просрочки",
    simBlockedCount: "Заблокировано задач",
    simMaterials: "Материалы корабля",
    simRequestedItems: "Элементов за запуск",
    simContextNote: "Заметка контекста",
    simContextPlaceholder: "Необязательное примечание…",
    simPaused: "Компания на паузе",
    simGoalConfirmed: "Цель уже утверждена",
    simHasEvidence: "Есть проверяемые факты",
    runCheck: "Проверить локально",
    runningCheck: "Проверка…",
    statusLabel: {
      proposed: "Предложение готово",
      skipped: "Не сработал",
      blocked: "Заблокировано ограничением",
    },
    proposalLabel: "Предложение",
    explanationLabel: "Объяснение",
    fingerprintLabel: "Детерминированный хеш",
    captainApprovalBadge: "Утверждает капитан",
    rosterLockedBadge: "Состав контролирует капитан",
    stepPassed: "Ок",
    stepFailed: "Стоп",
    stepDisabled: "Выкл",
    genericError: "Запрос отклонён. Проверьте параметры и повторите.",
    validationConstraint: "Выберите хотя бы одно ограничение.",
    foreignGameHint: "Область игры: hornhoof-ship (блоки из чужой игры отклоняются сервером).",
  },
  "pt-BR": {
    heading: "Blocos de habilidades",
    subtitle: "Monte habilidades determinísticas a partir de sinais, condições, ações e restrições do jogo.",
    loading: "Carregando blocos de habilidades…",
    loadError: "Não foi possível carregar os blocos de habilidades.",
    retry: "Tentar novamente",
    reloadLatest: "Recarregar versão atual",
    conflictNotice: "As habilidades foram alteradas em outra janela. Recarregue antes de salvar.",
    pausedNotice: "Empresa em pausa. A edição está bloqueada; a verificação local segue disponível.",
    readOnlyNotice: "Apenas o capitão (proprietário) pode editar os blocos de habilidades.",
    searchPlaceholder: "Buscar habilidades, blocos ou instruções…",
    agentFilter: "Tripulante",
    allCrew: "Equipe e modelos",
    unassignedTemplate: "Modelo sem agente",
    departedAgent: "Tripulante desligado",
    firstOfficerLabel: "Imediato",
    noAgentsNotice: "Ainda não há agentes contratados. As habilidades salvas permanecem como modelos até você conectar uma assinatura em Tripulação e atribuir um agente.",
    promptNoAgents: "Ainda não há agentes contratados — conecte uma assinatura em Tripulação para atribuir habilidades e compilar instruções reais.",
    promptError: "Não foi possível carregar as instruções compiladas para este agente.",
    newSkill: "Nova habilidade",
    fromTemplate: "Modelo",
    chooseTemplate: "Começar de um modelo…",
    tabSkills: "Habilidades",
    tabCatalog: "Catálogo de blocos",
    tabPrompt: "Prompt do modelo",
    emptySkills: "Nenhuma habilidade corresponde ao filtro.",
    emptyCatalog: "Nenhum bloco corresponde à busca.",
    builtInBadge: "Inicial",
    enabledBadge: "Ativo",
    disabledBadge: "Inativo",
    toggleOn: "Ativar",
    toggleOff: "Desativar",
    edit: "Editar",
    remove: "Excluir",
    useBlock: "Usar no construtor",
    kindLabel: {
      signal: "Sinal",
      condition: "Condição",
      action: "Ação",
      constraint: "Restrição",
    },
    builderTitleNew: "Montar nova habilidade",
    builderTitleEdit: "Editar habilidade",
    skillName: "Nome da habilidade",
    skillNamePlaceholder: "Ex.: Escalonamento de bloqueios",
    skillDesc: "Finalidade curta",
    skillDescPlaceholder: "O que esta habilidade verifica e propõe",
    assignAgent: "Agente responsável",
    skillEnabled: "Incluir habilidade nas requisições ao modelo",
    signalSlot: "1. Sinal",
    conditionSlot: "2. Condição",
    actionSlot: "3. Ação",
    constraintsSlot: "4. Restrições (pelo menos uma)",
    thresholdLabel: "Limite",
    blockActive: "Ativo",
    instructionBlocksTitle: "Blocos de instrução nomeados",
    addInstructionBlock: "Adicionar bloco",
    instructionTitlePlaceholder: "Título do bloco",
    instructionTextPlaceholder: "Texto separado enviado ao modelo quando ativado",
    customInstructionLabel: "Instrução personalizada",
    customInstructionPlaceholder: "Instruções adicionais opcionais…",
    saveSkill: "Salvar habilidade",
    saving: "Salvando…",
    cancelEdit: "Cancelar",
    savedNotice: "Habilidade salva.",
    deletedNotice: "Habilidade excluída.",
    promptHeading: "Prévia da requisição ao modelo",
    promptHint: "Habilidades e blocos desativados desaparecem imediatamente da requisição.",
    promptEmpty: "Nenhum bloco ativo para este agente.",
    promptIncludedCount: (n) => `${n} blocos ativos`,
    promptExcludedCount: (n) => `${n} excluídos`,
    simulatorHeading: "Verificação local determinística",
    simulatorHint: "A mesma entrada gera sempre a mesma proposta, explicação e assinatura.",
    simSignal: "Sinal recebido",
    simSeverity: "Severidade (1–5)",
    simOverdueDays: "Dias de atraso",
    simBlockedCount: "Tarefas bloqueadas",
    simMaterials: "Materiais da nave",
    simRequestedItems: "Itens por execução",
    simContextNote: "Nota de contexto",
    simContextPlaceholder: "Nota factual opcional…",
    simPaused: "Empresa em pausa",
    simGoalConfirmed: "Objetivo já confirmado",
    simHasEvidence: "Evidências verificáveis presentes",
    runCheck: "Executar verificação",
    runningCheck: "Verificando…",
    statusLabel: {
      proposed: "Proposta pronta",
      skipped: "Não acionado",
      blocked: "Bloqueado por restrição",
    },
    proposalLabel: "Proposta",
    explanationLabel: "Explicação",
    fingerprintLabel: "Hash determinístico",
    captainApprovalBadge: "Aprovação do capitão obrigatória",
    rosterLockedBadge: "Equipe controlada pelo capitão",
    stepPassed: "Ok",
    stepFailed: "Parar",
    stepDisabled: "Off",
    genericError: "Solicitação rejeitada. Verifique os dados e tente novamente.",
    validationConstraint: "Selecione pelo menos uma restrição.",
    foreignGameHint: "Escopo do jogo: hornhoof-ship (blocos de outro jogo são rejeitados pelo servidor).",
  },
};
