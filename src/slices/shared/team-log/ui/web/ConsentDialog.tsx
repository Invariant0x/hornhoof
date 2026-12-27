import { Badge, Button, Notice, Window, dialogStyles } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { Directory } from "@contract";
import type { PendingConsent } from "./chatAction";

type ConsentCopy = {
  title: string;
  confirm: string;
  cancel: string;
  applying: string;
  scheduleTag: string;
  meetingTag: string;
  directTag: string;
  actor: string;
  participants: string;
  recipient: string;
  cadence: string;
  everyMinutes: (m: number) => string;
  dailyAt: (at: string, tz: string) => string;
  onceIn: (m: number) => string;
  onceAt: (at: string, tz: string) => string;
  order: string;
  message: string;
  gatherHint: string;
  inviteHint: string;
  askHint: string;
  directHint: string;
};

const copy: Copy<ConsentCopy> = {
  en: {
    title: "Confirm proposed action",
    confirm: "Confirm",
    cancel: "Cancel",
    applying: "Applying…",
    scheduleTag: "Self-schedule",
    meetingTag: "Team meeting",
    directTag: "Colleague message",
    actor: "Proposed by",
    participants: "Participants",
    recipient: "Recipient",
    cadence: "Cadence",
    everyMinutes: (m) => (m === 1 ? "Every 1 minute" : `Every ${m} minutes`),
    dailyAt: (at, tz) => `Daily at ${at} (${tz})`,
    onceIn: (m) => `Once, in ${m} min`,
    onceAt: (at, tz) => `Once at ${at} (${tz})`,
    order: "Instruction",
    message: "Message",
    gatherHint: "Open a team meeting with the selected crew members.",
    inviteHint: "Invite the selected crew members to the team meeting.",
    askHint: "Send this question to the team meeting.",
    directHint: "Deliver this message through the colleague's inbox.",
  },
  ru: {
    title: "Подтвердить предложение",
    confirm: "Подтвердить",
    cancel: "Отмена",
    applying: "Применение…",
    scheduleTag: "Личное расписание",
    meetingTag: "Совещание команды",
    directTag: "Сообщение коллеге",
    actor: "Предложил",
    participants: "Участники",
    recipient: "Получатель",
    cadence: "Периодичность",
    everyMinutes: (m) => (m === 1 ? "Каждую 1 минуту" : `Каждые ${m} мин`),
    dailyAt: (at, tz) => `Ежедневно в ${at} (${tz})`,
    onceIn: (m) => `Один раз, через ${m} мин`,
    onceAt: (at, tz) => `Один раз в ${at} (${tz})`,
    order: "Поручение",
    message: "Сообщение",
    gatherHint: "Открыть совещание с выбранными сотрудниками.",
    inviteHint: "Пригласить выбранных сотрудников в совещание.",
    askHint: "Отправить этот вопрос в совещание команды.",
    directHint: "Доставить это сообщение через почтовый ящик коллеги.",
  },
  "pt-BR": {
    title: "Confirmar ação proposta",
    confirm: "Confirmar",
    cancel: "Cancelar",
    applying: "Aplicando…",
    scheduleTag: "Agendamento próprio",
    meetingTag: "Reunião da equipe",
    directTag: "Mensagem ao colega",
    actor: "Proposto por",
    participants: "Participantes",
    recipient: "Destinatário",
    cadence: "Frequência",
    everyMinutes: (m) => (m === 1 ? "A cada 1 minuto" : `A cada ${m} minutos`),
    dailyAt: (at, tz) => `Diário às ${at} (${tz})`,
    onceIn: (m) => `Uma vez, em ${m} min`,
    onceAt: (at, tz) => `Uma vez às ${at} (${tz})`,
    order: "Instrução",
    message: "Mensagem",
    gatherHint: "Abrir uma reunião de equipe com os membros selecionados.",
    inviteHint: "Convidar os membros selecionados para a reunião.",
    askHint: "Enviar esta pergunta para a reunião da equipe.",
    directHint: "Entregar esta mensagem pela caixa de entrada do colega.",
  },
};

function memberName(directory: Directory, id: string): string {
  return directory.members.find((m) => m.id === id)?.name ?? id;
}

export function ConsentDialog({
  proposal,
  directory,
  paused,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  proposal: PendingConsent;
  directory: Directory;
  paused: boolean;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const t = useCopy(copy);
  const actorName = memberName(directory, proposal.actorId);
  const tag =
    proposal.kind === "schedule"
      ? t.scheduleTag
      : proposal.kind === "direct"
        ? t.directTag
        : t.meetingTag;

  return (
    <Window size="note" title={t.title} onClose={busy ? () => {} : onCancel}>
      <div className={dialogStyles.consent}>
        <div className={dialogStyles.consentHead}>
          <Badge>{tag}</Badge>
          <span>
            {t.actor}: <strong>{actorName}</strong>
          </span>
        </div>

        {proposal.kind === "schedule" && (
          <>
            {proposal.targetId && proposal.targetId !== proposal.actorId && (
              <p className={dialogStyles.consentMeta}>
                {t.recipient}: <strong>{memberName(directory, proposal.targetId)}</strong>
              </p>
            )}
            <p className={dialogStyles.consentMeta}>
              {t.cadence}:{" "}
              <strong>
                {proposal.minutes !== undefined
                  ? (proposal.once ? t.onceIn : t.everyMinutes)(proposal.minutes)
                  : (proposal.once ? t.onceAt : t.dailyAt)(proposal.at ?? "", proposal.timeZone ?? "UTC")}
              </strong>
            </p>
            <p className={dialogStyles.consentLabel}>{t.order}</p>
            <p className={dialogStyles.consentText}>{proposal.order}</p>
          </>
        )}

        {proposal.kind === "gather" && (
          <>
            <p className={dialogStyles.consentMeta}>{t.gatherHint}</p>
            <p className={dialogStyles.consentLabel}>{t.participants}</p>
            <p className={dialogStyles.consentText}>
              {proposal.initialIds.map((id) => memberName(directory, id)).join(", ")}
            </p>
          </>
        )}

        {proposal.kind === "invite" && (
          <>
            <p className={dialogStyles.consentMeta}>{t.inviteHint}</p>
            <p className={dialogStyles.consentLabel}>{t.participants}</p>
            <p className={dialogStyles.consentText}>
              {proposal.agentIds.map((id) => memberName(directory, id)).join(", ")}
            </p>
          </>
        )}

        {proposal.kind === "ask" && (
          <>
            <p className={dialogStyles.consentMeta}>{t.askHint}</p>
            <p className={dialogStyles.consentLabel}>{t.message}</p>
            <p className={dialogStyles.consentText}>{proposal.text}</p>
          </>
        )}

        {proposal.kind === "direct" && (
          <>
            <p className={dialogStyles.consentMeta}>{t.directHint}</p>
            <p className={dialogStyles.consentMeta}>
              {t.recipient}: <strong>{memberName(directory, proposal.recipientId)}</strong>
            </p>
            <p className={dialogStyles.consentLabel}>{t.message}</p>
            <p className={dialogStyles.consentText}>{proposal.text}</p>
          </>
        )}

        {error && <Notice error>{error}</Notice>}

        <div className={dialogStyles.consentActions}>
          <Button variant="ghost" disabled={busy} onClick={onCancel}>
            {t.cancel}
          </Button>
          <Button variant="primary" disabled={busy || paused} onClick={onConfirm}>
            {busy ? t.applying : t.confirm}
          </Button>
        </div>
      </div>
    </Window>
  );
}
