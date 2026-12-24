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
  person: string;
  leaves: (computers: number, subscriptions: number) => string;
  working: (agents: number) => string;
};

/** The count with the form of its word, by the language's plural rules. */
const counted = (language: string, n: number, forms: Partial<Record<Intl.LDMLPluralRule, string>>) =>
  `${n} ${forms[new Intl.PluralRules(language).select(n)] ?? forms.other}`;

const copy: Copy<ExcludeCopy> = {
  en: {
    title: "Remove from crew",
    body: (name) => `${name} loses access on every device.`,
    kept: "History stays. Unfinished tasks go to the first officer with the work done.",
    confirm: "Remove from crew",
    cancel: "Cancel",
    applying: "Removing…",
    person: "Remove",
    leaves: (c, s) => {
      const gone = [
        c && counted("en", c, { one: "computer", other: "computers" }),
        s && counted("en", s, { one: "subscription", other: "subscriptions" }),
      ].filter(Boolean);
      return gone.length ? `${gone.join(" and ")} ${c + s === 1 ? "goes" : "go"}.` : "";
    },
    working: (n) => `${counted("en", n, { one: "agent is", other: "agents are" })} working there now; work not handed in is lost.`,
  },
  ru: {
    title: "Исключить из команды",
    body: (name) => `${name} потеряет доступ на всех устройствах.`,
    kept: "История останется. Незавершённые задачи вместе со сделанной работой перейдут старпому.",
    confirm: "Исключить из команды",
    cancel: "Отмена",
    applying: "Исключение…",
    person: "Исключить",
    leaves: (c, s) => {
      const gone = [
        c && counted("ru", c, { one: "компьютер", few: "компьютера", other: "компьютеров" }),
        s && counted("ru", s, { one: "подписка", few: "подписки", other: "подписок" }),
      ].filter(Boolean);
      const one = gone.length === 1 && new Intl.PluralRules("ru").select(c + s) === "one";
      return gone.length ? `${one ? "Уйдёт" : "Уйдут"} ${gone.join(" и ")}.` : "";
    },
    working: (n) => {
      const verb = new Intl.PluralRules("ru").select(n) === "one" ? "работает" : "работают";
      return `Сейчас там ${verb} ${counted("ru", n, { one: "агент", few: "агента", other: "агентов" })}, несданное пропадёт.`;
    },
  },
  "pt-BR": {
    title: "Remover da equipe",
    body: (name) => `${name} perde o acesso em todos os dispositivos.`,
    kept: "O histórico fica. Tarefas inacabadas passam ao imediato com o que já foi feito.",
    confirm: "Remover da equipe",
    cancel: "Cancelar",
    applying: "Removendo…",
    person: "Remover",
    leaves: (c, s) => {
      const gone = [
        c && counted("pt-BR", c, { one: "computador", other: "computadores" }),
        s && counted("pt-BR", s, { one: "assinatura", other: "assinaturas" }),
      ].filter(Boolean);
      return gone.length ? `${c + s === 1 ? "Sai" : "Saem"} ${gone.join(" e ")}.` : "";
    },
    working: (n) => `Há ${counted("pt-BR", n, { one: "agente", other: "agentes" })} trabalhando lá agora; o que não foi entregue se perde.`,
  },
};

export function ExcludeDialog({
  name,
  busy,
  error,
  onCancel,
  onConfirm,
  person,
}: {
  name: string;
  /** F101: a person goes, with what is theirs; `working`: agents busy on their computers now. */
  person?: { computers: number; subscriptions: number; working: number };
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const t = useCopy(copy);
  const second = person ? t.leaves(person.computers, person.subscriptions) : t.kept;
  return (
    <Window size="note" title={t.title} onClose={busy ? () => {} : onCancel}>
      <div className={dialogStyles.consent}>
        <p className={dialogStyles.consentMeta}>{t.body(name)}</p>
        {second && <p className={dialogStyles.consentMeta}>{second}</p>}
        {!!person?.working && <p className={dialogStyles.consentMeta}>{t.working(person.working)}</p>}
        {error && <Notice error>{error}</Notice>}
        <div className={dialogStyles.consentActions}>
          <Button variant="ghost" disabled={busy} onClick={onCancel}>
            {t.cancel}
          </Button>
          <Button variant="danger" disabled={busy} onClick={onConfirm}>
            {busy ? t.applying : person ? t.person : t.confirm}
          </Button>
        </div>
      </div>
    </Window>
  );
}
