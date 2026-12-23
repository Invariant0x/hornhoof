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
    body: (name) => `${name} loses access on every device.`,
    kept: "History stays. Unfinished tasks go to the first officer with the work done.",
    confirm: "Remove from crew",
    cancel: "Cancel",
    applying: "Removing…",
  },
  ru: {
    title: "Исключить из команды",
    body: (name) => `${name} потеряет доступ на всех устройствах.`,
    kept: "История останется. Незавершённые задачи вместе со сделанной работой перейдут старпому.",
    confirm: "Исключить из команды",
    cancel: "Отмена",
    applying: "Исключение…",
  },
  "pt-BR": {
    title: "Remover da equipe",
    body: (name) => `${name} perde o acesso em todos os dispositivos.`,
    kept: "O histórico fica. Tarefas inacabadas passam ao imediato com o que já foi feito.",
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
        <p className={dialogStyles.consentMeta}>{t.body(name)}</p>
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
