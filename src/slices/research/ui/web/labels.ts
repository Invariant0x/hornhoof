import type { Copy } from "#locale";
import type { ConfirmationLevel, DiscrepancyKind, ResearchMode } from "./client";

export interface ResearchLabels {
  title: string;
  subtitle: string;
  newBrief: string;
  refresh: string;
  loading: string;
  retry: string;
  pausedNotice: string;
  readOnlyOwnerNotice: string;
  noAgentsNotice: string;
  unassignedBrief: string;
  departedAgent: (id: string) => string;
  assignRequiredHint: string;
  departedHint: string;
  deliveredBadge: (name: string) => string;
  deduplicatedBadge: string;
  deliverySummary: (name: string, letterId: string, topic: string, deadline: string, limit: number) => string;
  searchPlaceholder: string;
  allAnalysts: string;
  tabBriefs: (count: number) => string;
  tabArchive: (count: number) => string;
  tabTool: string;
  emptyBriefs: string;
  briefsTitle: string;
  createBriefTitle: string;
  editBriefTitle: string;
  fieldTopic: string;
  topicPlaceholder: string;
  fieldAnalyst: string;
  fieldDeadline: string;
  fieldSourceLimit: string;
  fieldMode: string;
  modeMarkedArchive: string;
  modeLiveSearch: string;
  readConsentLabel: string;
  liveRequirementsHint: string;
  saveBrief: string;
  saving: string;
  runCheck: string;
  running: string;
  deleteBrief: string;
  editBrief: string;
  savedBrief: string;
  deletedBrief: string;
  reportReady: string;
  toolSaved: string;
  toolRemoved: string;
  archiveAdded: string;
  archiveDeleted: string;
  statusDraft: string;
  statusCompleted: string;
  reportTitle: string;
  noReportYet: string;
  originMarkedArchive: string;
  originLiveSearch: (toolName: string) => string;
  safetyReadOnly: string;
  statScanned: string;
  statIndependent: string;
  statDuplicates: string;
  statDiscrepancies: string;
  statSanitized: string;
  confirmationHeading: string;
  confirmationLabel: (level: ConfirmationLevel) => string;
  discrepanciesTitle: (count: number) => string;
  noDiscrepancies: string;
  discrepancyKindLabel: (kind: DiscrepancyKind) => string;
  sanitizedTitle: (count: number) => string;
  sanitizedNote: string;
  sourcesTitle: (count: number) => string;
  noSourcesFound: string;
  duplicatesCollapsed: (count: number) => string;
  fingerprintLabel: string;
  deadlineMeta: (deadline: string) => string;
  limitMeta: (limit: number) => string;
  archiveBanner: string;
  archiveBuiltInBadge: string;
  archiveCustomBadge: string;
  addArchiveTitle: string;
  fieldClipTitle: string;
  fieldClipUrl: string;
  fieldClipPublisher: string;
  fieldClipDate: string;
  fieldClipBody: string;
  fieldClipTags: string;
  fieldClipWireId: string;
  addClipButton: string;
  deleteClipButton: string;
  toolTitle: string;
  toolNotConnected: string;
  toolConnected: (name: string) => string;
  toolDisabledBadge: string;
  toolEnabledBadge: string;
  fieldToolName: string;
  fieldToolEndpoint: string;
  toolEndpointHint: string;
  toolEnabledLabel: string;
  saveToolButton: string;
  disconnectToolButton: string;
  modeLabel: (mode: ResearchMode) => string;
}

export const researchCopy: Copy<ResearchLabels> = {
  en: {
    title: "Open-source research",
    subtitle:
      "Assign an analyst a topic, deadline, and source limit. First checks run against the marked local archive; live search requires a connected tool and explicit read consent.",
    newBrief: "New brief",
    refresh: "Refresh",
    loading: "Loading research workspace…",
    retry: "Retry",
    pausedNotice: "Company is paused: editing briefs, tools, and running checks are blocked.",
    readOnlyOwnerNotice: "Only the workspace owner can create briefs or run source checks.",
    noAgentsNotice:
      "No hired agents yet. Briefs stay unassigned until you connect a subscription in Crew and assign an analyst.",
    unassignedBrief: "Unassigned draft",
    departedAgent: (id) => `Departed agent (${id})`,
    assignRequiredHint:
      "Assign an active hired analyst to deliver the topic, deadline, and source limit and run verification.",
    departedHint:
      "Assigned analyst was dismissed. Historical results stay readable; reassign to an active agent to run again.",
    deliveredBadge: (name) => `Delivered → ${name}`,
    deduplicatedBadge: "Deduplicated (no duplicate letter)",
    deliverySummary: (name, letterId, topic, deadline, limit) =>
      `Delivered to ${name}'s inbox (${letterId}) · Topic: "${topic}" · Deadline: ${deadline} · Limit: ${limit}`,
    searchPlaceholder: "Filter briefs or archive…",
    allAnalysts: "All analysts & unassigned",
    tabBriefs: (n) => `Briefs (${n})`,
    tabArchive: (n) => `Marked archive (${n})`,
    tabTool: "Live search tool",
    emptyBriefs: "No research briefs yet. Create a brief to run your first marked-archive check.",
    briefsTitle: "Research briefs",
    createBriefTitle: "New research brief",
    editBriefTitle: "Edit research brief",
    fieldTopic: "Topic",
    topicPlaceholder: "e.g. relay array thermal output",
    fieldAnalyst: "Analyst",
    fieldDeadline: "Deadline (YYYY-MM-DD)",
    fieldSourceLimit: "Source limit (1–20)",
    fieldMode: "Source mode",
    modeMarkedArchive: "Marked local archive (first check)",
    modeLiveSearch: "Live search (connected tool + read consent)",
    readConsentLabel: "I explicitly allow read-only access to live sources for this brief",
    liveRequirementsHint:
      "Live search stays locked until a read-only tool is connected and read consent is checked.",
    saveBrief: "Save brief",
    saving: "Saving…",
    runCheck: "Run verification",
    running: "Checking…",
    deleteBrief: "Delete",
    editBrief: "Edit",
    savedBrief: "Research brief saved.",
    deletedBrief: "Research brief removed.",
    reportReady: "Research report compiled (read-only).",
    toolSaved: "Read-only live search tool saved.",
    toolRemoved: "Live search tool disconnected.",
    archiveAdded: "Marked archive record added.",
    archiveDeleted: "Custom archive record removed.",
    statusDraft: "Draft",
    statusCompleted: "Verified",
    reportTitle: "Audit report",
    noReportYet: "Run verification to generate a dated, deduplicated report with confirmation status.",
    originMarkedArchive: "Marked local archive",
    originLiveSearch: (toolName) => `Live search · ${toolName}`,
    safetyReadOnly: "Read-only · No commands · No market edits",
    statScanned: "Scanned",
    statIndependent: "Independent",
    statDuplicates: "Duplicates collapsed",
    statDiscrepancies: "Discrepancies",
    statSanitized: "Directives stripped",
    confirmationHeading: "Confirmation level",
    confirmationLabel: (level) => {
      switch (level) {
        case "high":
          return "High";
        case "moderate":
          return "Moderate";
        case "low":
          return "Low";
        case "contested":
          return "Contested";
        case "none":
          return "None";
      }
    },
    discrepanciesTitle: (n) => `Discrepancies (${n})`,
    noDiscrepancies: "No discrepancies detected across independent sources.",
    discrepancyKindLabel: (kind) => {
      switch (kind) {
        case "numeric-conflict":
          return "Numeric conflict";
        case "status-conflict":
          return "Status conflict";
        case "date-conflict":
          return "Timeline gap";
      }
    },
    sanitizedTitle: (n) => `Untrusted directives stripped (${n})`,
    sanitizedNote:
      "Source page content is strictly read-only: embedded instructions were removed and never issued commands or altered market state.",
    sourcesTitle: (n) => `Independent sources (${n})`,
    noSourcesFound: "No matching sources found for this topic within the source limit.",
    duplicatesCollapsed: (n) =>
      `${n} duplicate copy(ies) collapsed — not counted as independent`,
    fingerprintLabel: "Report hash",
    deadlineMeta: (d) => `Deadline: ${d}`,
    limitMeta: (l) => `Limit: ${l}`,
    archiveBanner:
      "All records below are explicitly marked as local archive material for offline first verification.",
    archiveBuiltInBadge: "Marked archive",
    archiveCustomBadge: "Custom archive",
    addArchiveTitle: "Add marked archive clipping",
    fieldClipTitle: "Headline",
    fieldClipUrl: "Source URL (http/https)",
    fieldClipPublisher: "Publisher",
    fieldClipDate: "Date (YYYY-MM-DD)",
    fieldClipBody: "Excerpt text",
    fieldClipTags: "Tags (comma-separated)",
    fieldClipWireId: "Wire / syndication ID (optional)",
    addClipButton: "Add to archive",
    deleteClipButton: "Remove",
    toolTitle: "Read-only live search tool",
    toolNotConnected: "No live search tool connected. First checks use the marked local archive.",
    toolConnected: (name) => `Connected: ${name}`,
    toolDisabledBadge: "Disabled",
    toolEnabledBadge: "Enabled",
    fieldToolName: "Tool name",
    fieldToolEndpoint: "Read-only JSON endpoint",
    toolEndpointHint:
      "Public HTTPS JSON endpoint only. DNS addresses are verified before connecting; localhost and private IPs are blocked.",
    toolEnabledLabel: "Enable read-only live search tool",
    saveToolButton: "Save tool",
    disconnectToolButton: "Disconnect",
    modeLabel: (mode) =>
      mode === "marked-archive" ? "Marked archive" : "Live search",
  },
  ru: {
    title: "Обзор открытых источников",
    subtitle:
      "Поручите аналитику тему, срок и лимит источников. Первая проверка идёт по помеченному архиву; живой поиск требует подключённый инструмент и явное разрешение на чтение.",
    newBrief: "Новое поручение",
    refresh: "Обновить",
    loading: "Загрузка обзоров…",
    retry: "Повторить",
    pausedNotice: "Компания на паузе: изменение поручений, инструментов и запуск проверок заблокированы.",
    readOnlyOwnerNotice: "Создавать поручения и запускать проверки может только владелец.",
    noAgentsNotice:
      "Нанятых агентов пока нет. Поручения остаются без исполнителя, пока вы не подключите подписку в «Экипаже» и не назначите аналитика.",
    unassignedBrief: "Черновик без исполнителя",
    departedAgent: (id) => `Уволенный агент (${id})`,
    assignRequiredHint:
      "Назначьте нанятого аналитика, чтобы передать тему, срок и лимит и запустить проверку.",
    departedHint:
      "Назначенный аналитик уволен. Прошлый отчёт доступен для чтения; переназначьте действующего сотрудника для нового запуска.",
    deliveredBadge: (name) => `Доставлено → ${name}`,
    deduplicatedBadge: "Без дубля в ящике",
    deliverySummary: (name, letterId, topic, deadline, limit) =>
      `Доставлено в ящик «${name}» (${letterId}) · Тема: «${topic}» · Срок: ${deadline} · Лимит: ${limit}`,
    searchPlaceholder: "Фильтр поручений или архива…",
    allAnalysts: "Все аналитики и без назначения",
    tabBriefs: (n) => `Поручения (${n})`,
    tabArchive: (n) => `Помеченный архив (${n})`,
    tabTool: "Инструмент поиска",
    emptyBriefs: "Поручений пока нет. Создайте поручение для первой проверки по помеченному архиву.",
    briefsTitle: "Поручения на обзор",
    createBriefTitle: "Новое поручение аналитику",
    editBriefTitle: "Редактирование поручения",
    fieldTopic: "Тема обзора",
    topicPlaceholder: "например, relay array thermal output",
    fieldAnalyst: "Аналитик",
    fieldDeadline: "Срок (ГГГГ-ММ-ДД)",
    fieldSourceLimit: "Лимит источников (1–20)",
    fieldMode: "Режим источников",
    modeMarkedArchive: "Помеченный локальный архив (первая проверка)",
    modeLiveSearch: "Живой поиск (инструмент + согласие на чтение)",
    readConsentLabel: "Явно разрешаю чтение открытых источников в режиме «только чтение»",
    liveRequirementsHint:
      "Живой поиск заблокирован, пока не подключён инструмент чтения и не отмечено согласие.",
    saveBrief: "Сохранить поручение",
    saving: "Сохранение…",
    runCheck: "Запустить проверку",
    running: "Проверка…",
    deleteBrief: "Удалить",
    editBrief: "Изменить",
    savedBrief: "Поручение сохранено.",
    deletedBrief: "Поручение удалено.",
    reportReady: "Отчёт собран (только чтение).",
    toolSaved: "Инструмент живого поиска сохранён.",
    toolRemoved: "Инструмент живого поиска отключён.",
    archiveAdded: "Запись добавлена в помеченный архив.",
    archiveDeleted: "Пользовательская запись архива удалена.",
    statusDraft: "Черновик",
    statusCompleted: "Проверено",
    reportTitle: "Отчёт по проверке",
    noReportYet: "Запустите проверку, чтобы получить отчёт со ссылками, датами, расхождениями и степенью подтверждения.",
    originMarkedArchive: "Помеченный локальный архив",
    originLiveSearch: (toolName) => `Живой поиск · ${toolName}`,
    safetyReadOnly: "Только чтение · Без приказов · Без правок рынка",
    statScanned: "Просмотрено",
    statIndependent: "Независимых",
    statDuplicates: "Копий схлопнуто",
    statDiscrepancies: "Расхождений",
    statSanitized: "Инструкций вырезано",
    confirmationHeading: "Степень подтверждения",
    confirmationLabel: (level) => {
      switch (level) {
        case "high":
          return "Высокая";
        case "moderate":
          return "Средняя";
        case "low":
          return "Низкая";
        case "contested":
          return "Спорная";
        case "none":
          return "Нет данных";
      }
    },
    discrepanciesTitle: (n) => `Расхождения (${n})`,
    noDiscrepancies: "Расхождений между независимыми источниками не найдено.",
    discrepancyKindLabel: (kind) => {
      switch (kind) {
        case "numeric-conflict":
          return "Расхождение в числах";
        case "status-conflict":
          return "Расхождение в статусе";
        case "date-conflict":
          return "Разрыв по датам";
      }
    },
    sanitizedTitle: (n) => `Нейтрализованные инструкции из страниц (${n})`,
    sanitizedNote:
      "Содержимое страниц обрабатывается строго для чтения: встроенные приказы удалены и не влияют на задачи или игровой рынок.",
    sourcesTitle: (n) => `Независимые источники (${n})`,
    noSourcesFound: "Подходящих источников по теме в пределах лимита не найдено.",
    duplicatesCollapsed: (n) =>
      `Схлопнуто копий: ${n} — не засчитаны как независимые`,
    fingerprintLabel: "Хеш отчёта",
    deadlineMeta: (d) => `Срок: ${d}`,
    limitMeta: (l) => `Лимит: ${l}`,
    archiveBanner:
      "Все записи ниже явно помечены как локальный архив для первой автономной проверки.",
    archiveBuiltInBadge: "Помеченный архив",
    archiveCustomBadge: "Своя запись",
    addArchiveTitle: "Добавить запись в помеченный архив",
    fieldClipTitle: "Заголовок",
    fieldClipUrl: "Ссылка (http/https)",
    fieldClipPublisher: "Издатель",
    fieldClipDate: "Дата (ГГГГ-ММ-ДД)",
    fieldClipBody: "Текст выдержки",
    fieldClipTags: "Теги (через запятую)",
    fieldClipWireId: "ID ленты / перепечатки (необязательно)",
    addClipButton: "Добавить в архив",
    deleteClipButton: "Удалить",
    toolTitle: "Инструмент живого поиска (только чтение)",
    toolNotConnected: "Инструмент живого поиска не подключён. Первая проверка идёт по помеченному архиву.",
    toolConnected: (name) => `Подключён: ${name}`,
    toolDisabledBadge: "Отключён",
    toolEnabledBadge: "Включён",
    fieldToolName: "Название инструмента",
    fieldToolEndpoint: "Адрес JSON (только чтение)",
    toolEndpointHint:
      "Только публичный HTTPS-адрес JSON. Перед подключением проверяются все DNS-адреса; localhost и частные сети заблокированы.",
    toolEnabledLabel: "Включить инструмент живого поиска",
    saveToolButton: "Сохранить инструмент",
    disconnectToolButton: "Отключить",
    modeLabel: (mode) =>
      mode === "marked-archive" ? "Помеченный архив" : "Живой поиск",
  },
  "pt-BR": {
    title: "Pesquisa em fontes abertas",
    subtitle:
      "Atribua ao analista tema, prazo e limite de fontes. A primeira verificação usa o arquivo local marcado; busca ao vivo exige ferramenta conectada e permissão explícita de leitura.",
    newBrief: "Novo briefing",
    refresh: "Atualizar",
    loading: "Carregando pesquisa…",
    retry: "Tentar novamente",
    pausedNotice: "Empresa pausada: editar briefings, ferramentas e executar verificações estão bloqueados.",
    readOnlyOwnerNotice: "Apenas o proprietário pode criar briefings ou executar verificações.",
    noAgentsNotice:
      "Nenhum agente contratado ainda. Os briefings permanecem sem atribuição até você conectar uma assinatura em Tripulação.",
    unassignedBrief: "Rascunho sem analista",
    departedAgent: (id) => `Agente desligado (${id})`,
    assignRequiredHint:
      "Atribua um analista contratado para entregar tema, prazo e limite e executar a verificação.",
    departedHint:
      "O analista atribuído foi desligado. O relatório anterior segue legível; reatribua a um agente ativo para executar novamente.",
    deliveredBadge: (name) => `Entregue → ${name}`,
    deduplicatedBadge: "Sem duplicidade na caixa",
    deliverySummary: (name, letterId, topic, deadline, limit) =>
      `Entregue na caixa de ${name} (${letterId}) · Tema: "${topic}" · Prazo: ${deadline} · Limite: ${limit}`,
    searchPlaceholder: "Filtrar briefings ou arquivo…",
    allAnalysts: "Todos os analistas e sem atribuição",
    tabBriefs: (n) => `Briefings (${n})`,
    tabArchive: (n) => `Arquivo marcado (${n})`,
    tabTool: "Ferramenta ao vivo",
    emptyBriefs: "Nenhum briefing ainda. Crie um briefing para a primeira verificação no arquivo marcado.",
    briefsTitle: "Briefings de pesquisa",
    createBriefTitle: "Novo briefing de pesquisa",
    editBriefTitle: "Editar briefing de pesquisa",
    fieldTopic: "Tema",
    topicPlaceholder: "ex.: relay array thermal output",
    fieldAnalyst: "Analista",
    fieldDeadline: "Prazo (AAAA-MM-DD)",
    fieldSourceLimit: "Limite de fontes (1–20)",
    fieldMode: "Modo de fontes",
    modeMarkedArchive: "Arquivo local marcado (primeira verificação)",
    modeLiveSearch: "Busca ao vivo (ferramenta + permissão de leitura)",
    readConsentLabel: "Autorizo explicitamente leitura somente-leitura de fontes ao vivo para este briefing",
    liveRequirementsHint:
      "A busca ao vivo permanece bloqueada até conectar uma ferramenta de leitura e marcar a permissão.",
    saveBrief: "Salvar briefing",
    saving: "Salvando…",
    runCheck: "Executar verificação",
    running: "Verificando…",
    deleteBrief: "Excluir",
    editBrief: "Editar",
    savedBrief: "Briefing salvo.",
    deletedBrief: "Briefing excluído.",
    reportReady: "Relatório compilado (somente leitura).",
    toolSaved: "Ferramenta de busca ao vivo salva.",
    toolRemoved: "Ferramenta desconectada.",
    archiveAdded: "Registro adicionado ao arquivo marcado.",
    archiveDeleted: "Registro personalizado removido.",
    statusDraft: "Rascunho",
    statusCompleted: "Verificado",
    reportTitle: "Relatório de auditoria",
    noReportYet: "Execute a verificação para gerar um relatório com links, datas, divergências e grau de confirmação.",
    originMarkedArchive: "Arquivo local marcado",
    originLiveSearch: (toolName) => `Busca ao vivo · ${toolName}`,
    safetyReadOnly: "Somente leitura · Sem comandos · Sem alterar mercado",
    statScanned: "Analisadas",
    statIndependent: "Independentes",
    statDuplicates: "Cópias unificadas",
    statDiscrepancies: "Divergências",
    statSanitized: "Diretivas bloqueadas",
    confirmationHeading: "Grau de confirmação",
    confirmationLabel: (level) => {
      switch (level) {
        case "high":
          return "Alta";
        case "moderate":
          return "Moderada";
        case "low":
          return "Baixa";
        case "contested":
          return "Contestada";
        case "none":
          return "Sem dados";
      }
    },
    discrepanciesTitle: (n) => `Divergências (${n})`,
    noDiscrepancies: "Nenhuma divergência detectada entre fontes independentes.",
    discrepancyKindLabel: (kind) => {
      switch (kind) {
        case "numeric-conflict":
          return "Conflito numérico";
        case "status-conflict":
          return "Conflito de status";
        case "date-conflict":
          return "Diferença de datas";
      }
    },
    sanitizedTitle: (n) => `Diretivas não confiáveis removidas (${n})`,
    sanitizedNote:
      "O conteúdo das páginas é estritamente somente leitura: instruções embutidas foram removidas e nunca emitem comandos nem alteram o mercado.",
    sourcesTitle: (n) => `Fontes independentes (${n})`,
    noSourcesFound: "Nenhuma fonte correspondente encontrada dentro do limite.",
    duplicatesCollapsed: (n) =>
      `${n} cópia(s) duplicada(s) unificada(s) — não contam como independentes`,
    fingerprintLabel: "Hash do relatório",
    deadlineMeta: (d) => `Prazo: ${d}`,
    limitMeta: (l) => `Limite: ${l}`,
    archiveBanner:
      "Todos os registros abaixo são marcados explicitamente como arquivo local para a primeira verificação offline.",
    archiveBuiltInBadge: "Arquivo marcado",
    archiveCustomBadge: "Registro próprio",
    addArchiveTitle: "Adicionar recorte ao arquivo marcado",
    fieldClipTitle: "Título",
    fieldClipUrl: "URL da fonte (http/https)",
    fieldClipPublisher: "Publicador",
    fieldClipDate: "Data (AAAA-MM-DD)",
    fieldClipBody: "Texto do recorte",
    fieldClipTags: "Tags (separadas por vírgula)",
    fieldClipWireId: "ID de agência / cópia (opcional)",
    addClipButton: "Adicionar ao arquivo",
    deleteClipButton: "Remover",
    toolTitle: "Ferramenta de busca ao vivo (somente leitura)",
    toolNotConnected: "Nenhuma ferramenta ao vivo conectada. A primeira verificação usa o arquivo local marcado.",
    toolConnected: (name) => `Conectada: ${name}`,
    toolDisabledBadge: "Desativada",
    toolEnabledBadge: "Ativada",
    fieldToolName: "Nome da ferramenta",
    fieldToolEndpoint: "Endpoint JSON somente leitura",
    toolEndpointHint:
      "Apenas endpoint HTTPS público em JSON. Os IPs de DNS são validados antes da conexão; localhost e redes privadas são bloqueados.",
    toolEnabledLabel: "Ativar ferramenta de busca ao vivo",
    saveToolButton: "Salvar ferramenta",
    disconnectToolButton: "Desconectar",
    modeLabel: (mode) =>
      mode === "marked-archive" ? "Arquivo marcado" : "Busca ao vivo",
  },
};
