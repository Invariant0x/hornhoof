import type { Copy } from "#locale";
import type { SignalChannel, SignalSeverity, SignalStatus, WatchActivity } from "./client";

const SHIP_SPEED_KM_PER_SEC = 103;

function formatWatchDuration(ms: number): string {
  const totalSec = Math.floor(Math.max(0, ms) / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export interface SignalsLabels {
  title: string;
  subtitle: string;
  safetyBadge: string;
  refresh: string;
  loading: string;
  retry: string;
  pausedNotice: string;
  readOnlyOwnerNotice: string;
  noOfficersNotice: string;
  departedOfficerNotice: (id: string) => string;
  watchCardTitle: string;
  watchSharedBridge: string;
  watchParallelAntenna: string;
  watchActivityLabel: (activity: WatchActivity) => string;
  watchTelemetry: (activeWatchMs: number, watchCycle: number) => string;
  autonomousBadge: string;
  antennaOfflineHint: string;
  antennaOnlineHint: string;
  dutyOfficerLabel: string;
  unassignedWatch: string;
  departedOfficer: (id: string) => string;
  saveWatch: string;
  radioSilenceTitle: string;
  radioSilenceActiveBanner: string;
  radioSilenceReasonPlaceholder: string;
  enableSilence: string;
  liftSilence: string;
  statTransmitted: string;
  statBlocked: string;
  statChannels: string;
  tabSignals: (n: number) => string;
  tabChannels: (n: number) => string;
  tabLog: (n: number) => string;
  emptySignals: string;
  selectSignalHint: string;
  inspectSignal: string;
  proposeReply: string;
  approveTransmit: string;
  dismissButton: string;
  draftReplyLabel: string;
  draftReplyPlaceholder: string;
  proposedBy: (name: string) => string;
  localWatchDraftBadge: string;
  inboxDeliveredBadge: (letterId: string) => string;
  deduplicatedBadge: string;
  transmittedBanner: (id: string, approver: string) => string;
  transmittedLockedHint: string;
  silenceBlocksTransmitHint: string;
  officerRequiredHint: string;
  channelName: (ch: SignalChannel) => string;
  channelAvailable: string;
  channelRequiresAntenna: string;
  channelParallelBadge: string;
  severityLabel: (sev: SignalSeverity) => string;
  statusLabel: (status: SignalStatus) => string;
  ingestTitle: string;
  fieldChannel: string;
  fieldCallsign: string;
  fieldSubject: string;
  fieldBody: string;
  ingestButton: string;
  watchSaved: string;
  silenceEnabledNotice: string;
  silenceLiftedNotice: string;
  draftSavedNotice: string;
  transmittedNotice: string;
  dismissedNotice: string;
  ingestedNotice: string;
  emptyLog: string;
}

export const signalsCopy: Copy<SignalsLabels> = {
  en: {
    title: "Comms & external antenna",
    subtitle:
      "During Play, the assigned comms officer monitors available bands automatically alongside your work. Building Radio Room (07) adds parallel long-range channels.",
    safetyBadge: "In-world only · No real emails or messages",
    refresh: "Refresh",
    loading: "Loading comms console…",
    retry: "Retry",
    pausedNotice: "Company is paused: live watch is suspended and transmissions are blocked.",
    readOnlyOwnerNotice: "Only the captain (owner) can manage comms watch or approve transmissions.",
    noOfficersNotice:
      "No hired agents yet. Connect a subscription in Crew to assign a duty comms officer.",
    departedOfficerNotice: (id) =>
      `Assigned comms officer (${id}) is no longer in Crew. Live watch is halted until an active officer is assigned.`,
    watchCardTitle: "Comms watch & antenna",
    watchSharedBridge: "Shared bridge console",
    watchParallelAntenna: "Parallel watch with bridge",
    watchActivityLabel: (activity) => {
      switch (activity) {
        case "running":
          return "Live watch active";
        case "paused":
          return "Watch paused";
        case "idle-no-officer":
          return "Watch idle · assign officer";
        case "officer-departed":
          return "Watch halted · officer departed";
      }
    },
    watchTelemetry: (activeWatchMs, watchCycle) => {
      const km = Math.floor(Math.max(0, activeWatchMs) / 1000) * SHIP_SPEED_KM_PER_SEC;
      return `Active watch: ${formatWatchDuration(activeWatchMs)} · ${km.toLocaleString("en-US")} km · cycle #${watchCycle}`;
    },
    autonomousBadge: "Auto watch",
    antennaOfflineHint:
      "External antenna (Radio Room, module 07) is not built yet. Live watch observes short-range bridge channels only.",
    antennaOnlineHint:
      "External antenna (Radio Room, module 07) is online and observing long-range channels in parallel with the bridge.",
    dutyOfficerLabel: "Duty comms officer",
    unassignedWatch: "Unassigned watch",
    departedOfficer: (id) => `Departed agent (${id})`,
    saveWatch: "Assign watch",
    radioSilenceTitle: "Radio silence (EMCON)",
    radioSilenceActiveBanner:
      "RADIO SILENCE ACTIVE — all outgoing signals are strictly blocked on server and console.",
    radioSilenceReasonPlaceholder: "Optional reason (e.g. silent transit)",
    enableSilence: "Enable radio silence",
    liftSilence: "Lift radio silence",
    statTransmitted: "In-world sent",
    statBlocked: "Blocked (silence)",
    statChannels: "Live channels",
    tabSignals: (n) => `Signals (${n})`,
    tabChannels: (n) => `Channels (${n})`,
    tabLog: (n) => `Event log (${n})`,
    emptySignals:
      "No signals received yet. Assign an active comms officer while Play is running — incoming transmissions will be logged automatically.",
    selectSignalHint: "Select an incoming signal to review or draft an in-world reply.",
    inspectSignal: "Inspect",
    proposeReply: "Send triage to officer",
    approveTransmit: "Approve & transmit (in-world)",
    dismissButton: "Dismiss",
    draftReplyLabel: "Proposed in-world reply",
    draftReplyPlaceholder: "Leave empty for duty officer template, or edit before assigning/transmitting…",
    proposedBy: (name) => `Drafted by ${name}`,
    localWatchDraftBadge: "Watch draft · local only",
    inboxDeliveredBadge: (lid) => `Officer inbox: ${lid}`,
    deduplicatedBadge: "Deduplicated",
    transmittedBanner: (id, approver) =>
      `Logged in-world transmission ${id} (approved by ${approver}; no external email or message sent).`,
    transmittedLockedHint: "Transmission is logged and locked — repeat transmit is blocked.",
    silenceBlocksTransmitHint: "Radio silence is active: lift silence before transmitting.",
    officerRequiredHint: "Assign an active hired comms officer before drafting replies.",
    channelName: (ch) => {
      switch (ch) {
        case "local-beacon":
          return "Local beacon (Bridge)";
        case "docking-control":
          return "Docking control (Bridge)";
        case "deep-relay":
          return "Deep relay (External antenna)";
        case "distress-band":
          return "Distress band (External antenna)";
      }
    },
    channelAvailable: "Available",
    channelRequiresAntenna: "Requires Radio Room (07)",
    channelParallelBadge: "Parallel with bridge",
    severityLabel: (sev) => {
      switch (sev) {
        case "routine":
          return "Routine";
        case "advisory":
          return "Advisory";
        case "priority":
          return "Priority";
      }
    },
    statusLabel: (status) => {
      switch (status) {
        case "incoming":
          return "Incoming";
        case "drafted":
          return "Drafted";
        case "transmitted":
          return "Transmitted";
        case "dismissed":
          return "Dismissed";
      }
    },
    ingestTitle: "Log in-world signal",
    fieldChannel: "Channel",
    fieldCallsign: "Callsign",
    fieldSubject: "Subject",
    fieldBody: "Signal payload",
    ingestButton: "Log signal",
    watchSaved: "Comms duty watch updated.",
    silenceEnabledNotice: "Radio silence enabled: outgoing transmissions blocked.",
    silenceLiftedNotice: "Radio silence lifted.",
    draftSavedNotice: "Triage assignment delivered to duty officer's inbox.",
    transmittedNotice: "In-world transmission logged (no external email/message sent).",
    dismissedNotice: "Signal dismissed.",
    ingestedNotice: "In-world signal logged.",
    emptyLog: "No comms events recorded yet.",
  },
  ru: {
    title: "Отдел связи и внешняя антенна",
    subtitle:
      "Во время Play назначенный дежурный сам ведёт вахту по доступным каналам параллельно с вашей работой. Постройка Радиорубки (07) открывает дальние диапазоны.",
    safetyBadge: "Только внутри игры · Без настоящих писем и сообщений",
    refresh: "Обновить",
    loading: "Загрузка отдела связи…",
    retry: "Повторить",
    pausedNotice: "Компания на паузе: живая вахта приостановлена, передача заблокирована.",
    readOnlyOwnerNotice: "Управлять связью и утверждать ответы может только капитан (владелец).",
    noOfficersNotice:
      "Нанятых агентов пока нет. Подключите подписку в «Экипаже», чтобы назначить дежурного связиста.",
    departedOfficerNotice: (id) =>
      `Назначенный дежурный (${id}) уволен из экипажа. Вахта остановлена до назначения действующего сотрудника.`,
    watchCardTitle: "Вахта связи и антенна",
    watchSharedBridge: "Общий пульт мостика",
    watchParallelAntenna: "Параллельно с мостиком",
    watchActivityLabel: (activity) => {
      switch (activity) {
        case "running":
          return "Живая вахта активна";
        case "paused":
          return "Вахта на паузе";
        case "idle-no-officer":
          return "Вахта ждёт дежурного";
        case "officer-departed":
          return "Вахта остановлена · уволен";
      }
    },
    watchTelemetry: (activeWatchMs, watchCycle) => {
      const km = Math.floor(Math.max(0, activeWatchMs) / 1000) * SHIP_SPEED_KM_PER_SEC;
      return `Активная вахта: ${formatWatchDuration(activeWatchMs)} · ${km.toLocaleString("ru-RU")} км · цикл #${watchCycle}`;
    },
    autonomousBadge: "Автовахта",
    antennaOfflineHint:
      "Внешняя антенна (Радиорубка, отсек 07) ещё не построена. Вахта слушает только ближние каналы мостика.",
    antennaOnlineHint:
      "Внешняя антенна (Радиорубка, отсек 07) работает: дальние каналы прослушиваются параллельно с мостиком.",
    dutyOfficerLabel: "Дежурный связист",
    unassignedWatch: "Вахта не назначена",
    departedOfficer: (id) => `Уволенный агент (${id})`,
    saveWatch: "Назначить вахту",
    radioSilenceTitle: "Режим радиомолчания",
    radioSilenceActiveBanner:
      "РАДИОМОЛЧАНИЕ ВКЛЮЧЕНО — все исходящие сигналы жёстко заблокированы на сервере и пульте.",
    radioSilenceReasonPlaceholder: "Причина (необязательно, например, скрытный проход)",
    enableSilence: "Включить радиомолчание",
    liftSilence: "Снять радиомолчание",
    statTransmitted: "Передано в игре",
    statBlocked: "Блокировок",
    statChannels: "Доступно каналов",
    tabSignals: (n) => `Сигналы (${n})`,
    tabChannels: (n) => `Каналы (${n})`,
    tabLog: (n) => `Журнал (${n})`,
    emptySignals:
      "Сигналов пока нет. Назначьте действующего связиста в режиме Play — входящие сигналы появятся автоматически.",
    selectSignalHint: "Выберите входящий сигнал для разбора и подготовки ответа.",
    inspectSignal: "Открыть",
    proposeReply: "Поручить дежурному",
    approveTransmit: "Утвердить и передать (в игре)",
    dismissButton: "Скрыть",
    draftReplyLabel: "Предложенный игровой ответ",
    draftReplyPlaceholder: "Оставьте пустым для шаблона дежурного или отредактируйте текст…",
    proposedBy: (name) => `Подготовил: ${name}`,
    localWatchDraftBadge: "Черновик вахты · локально",
    inboxDeliveredBadge: (lid) => `Ящик дежурного: ${lid}`,
    deduplicatedBadge: "Без дубля",
    transmittedBanner: (id, approver) =>
      `Записана игровая передача ${id} (утвердил ${approver}; настоящие письма и сообщения не отправляются).`,
    transmittedLockedHint: "Передача уже зафиксирована — повторная отправка заблокирована.",
    silenceBlocksTransmitHint: "Активно радиомолчание: снимите запрет перед передачей.",
    officerRequiredHint: "Назначьте действующего нанятого связиста для подготовки ответа.",
    channelName: (ch) => {
      switch (ch) {
        case "local-beacon":
          return "Ближний маяк (Мостик)";
        case "docking-control":
          return "Стыковочный контроль (Мостик)";
        case "deep-relay":
          return "Дальний ретранслятор (Антенна)";
        case "distress-band":
          return "Аварийный диапазон (Антенна)";
      }
    },
    channelAvailable: "Доступен",
    channelRequiresAntenna: "Нужна Радиорубка (07)",
    channelParallelBadge: "Параллельно с мостиком",
    severityLabel: (sev) => {
      switch (sev) {
        case "routine":
          return "Штатный";
        case "advisory":
          return "Уведомление";
        case "priority":
          return "Приоритет";
      }
    },
    statusLabel: (status) => {
      switch (status) {
        case "incoming":
          return "Входящий";
        case "drafted":
          return "Черновик ответа";
        case "transmitted":
          return "Передан";
        case "dismissed":
          return "Закрыт";
      }
    },
    ingestTitle: "Записать игровой сигнал",
    fieldChannel: "Канал",
    fieldCallsign: "Позывной",
    fieldSubject: "Тема",
    fieldBody: "Текст сигнала",
    ingestButton: "Добавить сигнал",
    watchSaved: "Вахта отдела связи обновлена.",
    silenceEnabledNotice: "Радиомолчание включено: исходящие сигналы заблокированы.",
    silenceLiftedNotice: "Радиомолчание снято.",
    draftSavedNotice: "Поручение доставлено в рабочий ящик дежурного.",
    transmittedNotice: "Игровая передача зафиксирована (внешние сообщения не отправляются).",
    dismissedNotice: "Сигнал закрыт.",
    ingestedNotice: "Игровой сигнал записан.",
    emptyLog: "Событий связи пока нет.",
  },
  "pt-BR": {
    title: "Comunicações e antena externa",
    subtitle:
      "Durante o modo Play, o oficial designado monitora os canais disponíveis automaticamente em paralelo. Construir a Sala de Rádio (07) abre faixas de longo alcance.",
    safetyBadge: "Apenas no jogo · Sem e-mails ou mensagens reais",
    refresh: "Atualizar",
    loading: "Carregando comunicações…",
    retry: "Tentar novamente",
    pausedNotice: "Empresa pausada: plantão ao vivo suspenso e transmissões bloqueadas.",
    readOnlyOwnerNotice: "Apenas o capitão (proprietário) pode gerenciar comunicações e aprovar envios.",
    noOfficersNotice:
      "Nenhum agente contratado ainda. Conecte uma assinatura em Tripulação para designar o oficial de comunicações.",
    departedOfficerNotice: (id) =>
      `O oficial designado (${id}) não está mais na tripulação. O plantão ao vivo está parado até reatribuir um agente ativo.`,
    watchCardTitle: "Plantão de comunicações e antena",
    watchSharedBridge: "Console compartilhado da ponte",
    watchParallelAntenna: "Observação paralela à ponte",
    watchActivityLabel: (activity) => {
      switch (activity) {
        case "running":
          return "Plantão ativo";
        case "paused":
          return "Plantão pausado";
        case "idle-no-officer":
          return "Aguardando oficial";
        case "officer-departed":
          return "Plantão parado · desligado";
      }
    },
    watchTelemetry: (activeWatchMs, watchCycle) => {
      const km = Math.floor(Math.max(0, activeWatchMs) / 1000) * SHIP_SPEED_KM_PER_SEC;
      return `Plantão ativo: ${formatWatchDuration(activeWatchMs)} · ${km.toLocaleString("pt-BR")} km · ciclo #${watchCycle}`;
    },
    autonomousBadge: "Plantão auto",
    antennaOfflineHint:
      "A antena externa (Sala de Rádio, módulo 07) ainda não foi construída. O plantão monitora apenas os canais da ponte.",
    antennaOnlineHint:
      "A antena externa (Sala de Rádio, módulo 07) está ativa e monitora canais de longo alcance em paralelo com a ponte.",
    dutyOfficerLabel: "Oficial de comunicações",
    unassignedWatch: "Plantão sem atribuição",
    departedOfficer: (id) => `Agente desligado (${id})`,
    saveWatch: "Atribuir plantão",
    radioSilenceTitle: "Silêncio de rádio (EMCON)",
    radioSilenceActiveBanner:
      "SILÊNCIO DE RÁDIO ATIVO — todos os sinais de saída estão bloqueados no servidor e no console.",
    radioSilenceReasonPlaceholder: "Motivo opcional (ex.: trânsito silencioso)",
    enableSilence: "Ativar silêncio de rádio",
    liftSilence: "Suspender silêncio",
    statTransmitted: "Enviados no jogo",
    statBlocked: "Bloqueados",
    statChannels: "Canais ativos",
    tabSignals: (n) => `Sinais (${n})`,
    tabChannels: (n) => `Canais (${n})`,
    tabLog: (n) => `Registro (${n})`,
    emptySignals:
      "Nenhum sinal recebido ainda. Designe um oficial ativo durante o modo Play — novos sinais chegarão automaticamente.",
    selectSignalHint: "Selecione um sinal recebido para revisar ou preparar uma resposta.",
    inspectSignal: "Abrir",
    proposeReply: "Enviar ao oficial",
    approveTransmit: "Aprovar e transmitir (jogo)",
    dismissButton: "Arquivar",
    draftReplyLabel: "Resposta proposta no jogo",
    draftReplyPlaceholder: "Deixe em branco para o modelo do oficial ou edite antes de enviar…",
    proposedBy: (name) => `Redigido por ${name}`,
    localWatchDraftBadge: "Rascunho do plantão · local",
    inboxDeliveredBadge: (lid) => `Caixa do oficial: ${lid}`,
    deduplicatedBadge: "Sem duplicidade",
    transmittedBanner: (id, approver) =>
      `Transmissão do jogo ${id} registrada (aprovada por ${approver}; nenhum e-mail ou mensagem real enviado).`,
    transmittedLockedHint: "Transmissão já registrada e bloqueada — reenvio impedido.",
    silenceBlocksTransmitHint: "Silêncio de rádio ativo: suspenda antes de transmitir.",
    officerRequiredHint: "Designe um oficial contratado ativo antes de propor respostas.",
    channelName: (ch) => {
      switch (ch) {
        case "local-beacon":
          return "Farol local (Ponte)";
        case "docking-control":
          return "Controle de doca (Ponte)";
        case "deep-relay":
          return "Relé profundo (Antena externa)";
        case "distress-band":
          return "Faixa de socorro (Antena externa)";
      }
    },
    channelAvailable: "Disponível",
    channelRequiresAntenna: "Requer Sala de Rádio (07)",
    channelParallelBadge: "Paralelo à ponte",
    severityLabel: (sev) => {
      switch (sev) {
        case "routine":
          return "Rotina";
        case "advisory":
          return "Aviso";
        case "priority":
          return "Prioridade";
      }
    },
    statusLabel: (status) => {
      switch (status) {
        case "incoming":
          return "Recebido";
        case "drafted":
          return "Rascunho";
        case "transmitted":
          return "Transmitido";
        case "dismissed":
          return "Arquivado";
      }
    },
    ingestTitle: "Registrar sinal do jogo",
    fieldChannel: "Canal",
    fieldCallsign: "Indicativo",
    fieldSubject: "Assunto",
    fieldBody: "Conteúdo do sinal",
    ingestButton: "Registrar sinal",
    watchSaved: "Plantão de comunicações atualizado.",
    silenceEnabledNotice: "Silêncio de rádio ativado: transmissões bloqueadas.",
    silenceLiftedNotice: "Silêncio de rádio suspenso.",
    draftSavedNotice: "Triagem entregue na caixa de trabalho do oficial.",
    transmittedNotice: "Transmissão no jogo registrada (nenhuma mensagem externa enviada).",
    dismissedNotice: "Sinal arquivado.",
    ingestedNotice: "Sinal do jogo registrado.",
    emptyLog: "Nenhum evento de comunicação registrado ainda.",
  },
};
