import type { Copy } from "#locale";

export type CanonCopy = {
  heading: string;
  loading: string;
  loadError: string;
  forbidden: string;
  noCandidates: string;
  activeNone: string;
  activeNow: string;
  broken: string;
  candidates: string;
  pickOne: string;
  edition: string;
  version: string;
  identifier: string;
  hash: string;
  parent: string;
  changes: string;
  added: string;
  removed: string;
  changed: string;
  noChanges: string;
  consequences: string;
  projects: string;
  projectsNone: string;
  becomesErrors: string;
  migration: string;
  compat: string;
  typeToConfirm: string;
  typePlaceholder: string;
  approve: string;
  decline: string;
  approved: string;
  alreadyApproved: string;
  declined: string;
  alreadyDeclined: string;
  statusApproved: string;
  statusUnverified: string;
  actionError: string;
};

export const copy: Copy<CanonCopy> = {
  en: {
    heading: "Approve a canon rule",
    loading: "Loading editions…",
    loadError: "Could not load the editions.",
    forbidden: "This screen is for the owner of the system.",
    noCandidates: "There are no editions waiting.",
    activeNone: "No edition is active yet.",
    activeNow: "Active edition",
    broken: "The history of confirmations is broken at line {line}: {reason}. Decisions are stopped until it is repaired.",
    candidates: "Editions",
    pickOne: "Pick an edition.",
    edition: "Exact edition",
    version: "Version",
    identifier: "Identifier",
    hash: "Hash",
    parent: "Replaces",
    changes: "Changes against the active edition",
    added: "Added",
    removed: "Removed",
    changed: "Changed",
    noChanges: "No rule changes.",
    consequences: "Consequences",
    projects: "Projects pinned to the active edition",
    projectsNone: "None.",
    becomesErrors: "Rules added or changed here are checked from the next check on: {rules} of them, {removed} removed.",
    migration: "Migration plan",
    compat: "Compatible with",
    typeToConfirm: "Type the identifier of this edition to confirm",
    typePlaceholder: "version-hash",
    approve: "Approve this edition",
    decline: "Decline",
    approved: "This edition is now in force.",
    alreadyApproved: "Already approved.",
    declined: "Declined.",
    alreadyDeclined: "This edition was already declined.",
    statusApproved: "approved",
    statusUnverified: "does not match its hash",
    actionError: "The system refused: {message}",
  },
  ru: {
    heading: "Утвердить правило канона",
    loading: "Загружаем редакции…",
    loadError: "Не удалось загрузить редакции.",
    forbidden: "Этот экран для владельца системы.",
    noCandidates: "Редакций на утверждении нет.",
    activeNone: "Действующей редакции пока нет.",
    activeNow: "Действующая редакция",
    broken: "История подтверждений нарушена на строке {line}: {reason}. Решения остановлены, пока её не восстановят.",
    candidates: "Редакции",
    pickOne: "Выберите редакцию.",
    edition: "Точная редакция",
    version: "Версия",
    identifier: "Идентификатор",
    hash: "Хеш",
    parent: "Заменяет",
    changes: "Изменения относительно действующей",
    added: "Добавлено",
    removed: "Ушло",
    changed: "Изменено",
    noChanges: "Правила не меняются.",
    consequences: "Последствия",
    projects: "Проекты на действующей редакции",
    projectsNone: "Нет.",
    becomesErrors: "Добавленные и изменённые правила проверяются со следующей проверки: {rules}, ушло: {removed}.",
    migration: "План миграции",
    compat: "Совместимо с",
    typeToConfirm: "Введите идентификатор этой редакции, чтобы подтвердить",
    typePlaceholder: "версия-хеш",
    approve: "Утвердить эту редакцию",
    decline: "Отклонить",
    approved: "Редакция действует.",
    alreadyApproved: "Уже утверждена.",
    declined: "Отклонено.",
    alreadyDeclined: "Эта редакция уже была отклонена.",
    statusApproved: "утверждена",
    statusUnverified: "не сходится со своим хешем",
    actionError: "Система отказала: {message}",
  },
  "pt-BR": {
    heading: "Aprovar uma regra do cânone",
    loading: "Carregando edições…",
    loadError: "Não foi possível carregar as edições.",
    forbidden: "Esta tela é do dono do sistema.",
    noCandidates: "Não há edições aguardando.",
    activeNone: "Ainda não há edição ativa.",
    activeNow: "Edição ativa",
    broken: "O histórico de confirmações está quebrado na linha {line}: {reason}. As decisões ficam paradas até o reparo.",
    candidates: "Edições",
    pickOne: "Escolha uma edição.",
    edition: "Edição exata",
    version: "Versão",
    identifier: "Identificador",
    hash: "Hash",
    parent: "Substitui",
    changes: "Mudanças em relação à ativa",
    added: "Adicionadas",
    removed: "Removidas",
    changed: "Alteradas",
    noChanges: "Nenhuma regra muda.",
    consequences: "Consequências",
    projects: "Projetos na edição ativa",
    projectsNone: "Nenhum.",
    becomesErrors: "Regras adicionadas ou alteradas são verificadas a partir da próxima verificação: {rules}; removidas: {removed}.",
    migration: "Plano de migração",
    compat: "Compatível com",
    typeToConfirm: "Digite o identificador desta edição para confirmar",
    typePlaceholder: "versão-hash",
    approve: "Aprovar esta edição",
    decline: "Recusar",
    approved: "A edição está em vigor.",
    alreadyApproved: "Já aprovada.",
    declined: "Recusada.",
    alreadyDeclined: "Esta edição já tinha sido recusada.",
    statusApproved: "aprovada",
    statusUnverified: "não confere com o hash",
    actionError: "O sistema recusou: {message}",
  },
};
