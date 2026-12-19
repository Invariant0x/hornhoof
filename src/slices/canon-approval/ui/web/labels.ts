import type { Copy } from "#locale";

export type CanonCopy = {
  heading: string;
  subtitle: string;
  loading: string;
  loadError: string;
  retry: string;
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
    subtitle: "Only the owner of the whole system confirms an exact edition. The confirmation applies to this edition only.",
    loading: "Loading editions…",
    loadError: "Could not load the editions.",
    retry: "Retry",
    forbidden: "This screen is for the owner of the system.",
    noCandidates: "There are no editions waiting.",
    activeNone: "No edition is active yet.",
    activeNow: "Active edition",
    broken: "The history of confirmations is broken at line {line}: {reason}. Decisions are stopped until it is repaired.",
    candidates: "Editions",
    pickOne: "Pick an edition to see what it changes.",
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
    approved: "Approved. This edition is now the active one.",
    alreadyApproved: "This edition was already approved; nothing was written again.",
    declined: "Declined. The active edition stays as it was.",
    alreadyDeclined: "This edition was already declined.",
    statusApproved: "approved",
    statusUnverified: "does not match its hash",
    actionError: "The system refused: {message}",
  },
  ru: {
    heading: "Утвердить правило канона",
    subtitle: "Точную редакцию утверждает только владелец всей системы. Подтверждение относится только к этой редакции.",
    loading: "Загружаем редакции…",
    loadError: "Не удалось загрузить редакции.",
    retry: "Повторить",
    forbidden: "Этот экран для владельца системы.",
    noCandidates: "Редакций на утверждении нет.",
    activeNone: "Действующей редакции пока нет.",
    activeNow: "Действующая редакция",
    broken: "История подтверждений нарушена на строке {line}: {reason}. Решения остановлены, пока её не восстановят.",
    candidates: "Редакции",
    pickOne: "Выберите редакцию, чтобы увидеть, что она меняет.",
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
    approved: "Утверждено. Эта редакция теперь действующая.",
    alreadyApproved: "Эта редакция уже была утверждена, повторно ничего не записано.",
    declined: "Отклонено. Действующая редакция не изменилась.",
    alreadyDeclined: "Эта редакция уже была отклонена.",
    statusApproved: "утверждена",
    statusUnverified: "не сходится со своим хешем",
    actionError: "Система отказала: {message}",
  },
  "pt-BR": {
    heading: "Aprovar uma regra do cânone",
    subtitle: "Somente o dono de todo o sistema confirma uma edição exata. A confirmação vale só para esta edição.",
    loading: "Carregando edições…",
    loadError: "Não foi possível carregar as edições.",
    retry: "Tentar de novo",
    forbidden: "Esta tela é do dono do sistema.",
    noCandidates: "Não há edições aguardando.",
    activeNone: "Ainda não há edição ativa.",
    activeNow: "Edição ativa",
    broken: "O histórico de confirmações está quebrado na linha {line}: {reason}. As decisões ficam paradas até o reparo.",
    candidates: "Edições",
    pickOne: "Escolha uma edição para ver o que ela muda.",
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
    approved: "Aprovada. Esta edição agora é a ativa.",
    alreadyApproved: "Esta edição já estava aprovada; nada foi gravado de novo.",
    declined: "Recusada. A edição ativa continua como estava.",
    alreadyDeclined: "Esta edição já tinha sido recusada.",
    statusApproved: "aprovada",
    statusUnverified: "não confere com o hash",
    actionError: "O sistema recusou: {message}",
  },
};
