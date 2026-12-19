import { Button, Notice, Window, dialogStyles } from "#controls";
import { useCopy, type Copy } from "#locale";

/** F76: the one confirmation for removing a crew member, from the card and from the personal chat alike. */
type ExcludeCopy = {
  title: string;
  body: (name: string) => string;
  kept: string;
  confirm: string;
  cancel: string;
  applying: string;
};

const copy: Copy<ExcludeCopy> = {
  en: {
    title: "Remove from crew",
    body: (name) => `${name} will leave the crew on every device. Their live access stops.`,
    kept: "Their history and data are kept. Unfinished tasks go to the orchestrator for reassignment with the work done so far.",
    confirm: "Remove from crew",
    cancel: "Cancel",
    applying: "Removing…",
  },
  ru: {
    title: "Исключить из команды",
    body: (name) => `${name} покинет команду на всех устройствах. Живой доступ будет закрыт.`,
    kept: "История и данные сохранятся. Незавершённые задачи перейдут оркестратору для переназначения вместе с уже сделанной работой.",
    confirm: "Исключить из команды",
    cancel: "Отмена",
    applying: "Исключение…",
  },
  "pt-BR": {
    title: "Remover da equipe",
    body: (name) => `${name} sairá da equipe em todos os dispositivos. O acesso ao vivo será encerrado.`,
    kept: "O histórico e os dados são mantidos. As tarefas não concluídas vão para o orquestrador para reatribuição com o trabalho já feito.",
    confirm: "Remover da equipe",
    cancel: "Cancelar",
    applying: "Removendo…",
  },
};

export function ExcludeDialog({
  name,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  name: string;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const t = useCopy(copy);
  return (
    <Window size="note" title={t.title} onClose={busy ? () => {} : onCancel}>
      <div className={dialogStyles.consent}>
        <p className={dialogStyles.consentText}>{t.body(name)}</p>
        <p className={dialogStyles.consentMeta}>{t.kept}</p>
        {error && <Notice error>{error}</Notice>}
        <div className={dialogStyles.consentActions}>
          <Button variant="ghost" disabled={busy} onClick={onCancel}>
            {t.cancel}
          </Button>
          <Button variant="danger" disabled={busy} onClick={onConfirm}>
            {busy ? t.applying : t.confirm}
          </Button>
        </div>
      </div>
    </Window>
  );
}
