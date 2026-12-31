import { ConfirmWindow, Notice, Select, dialogStyles } from "#controls";
import { useCopy, type Copy } from "#locale";
import { useState } from "react";

/** F76: the one confirmation for removing a crew member, from the card and from the personal chat alike. */
type ExcludeCopy = {
  title: string;
  body: (name: string) => string;
  kept: string;
  confirm: string;
  applying: string;
  successor: string;
  choose: string;
  person: string;
  leaves: (computers: number, subscriptions: number) => string;
  working: (agents: number) => string;
  /** How many open tasks the person answers for. */
  tasks: (open: number) => string;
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
    applying: "Removing…",
    successor: "New first officer",
    choose: "Choose an agent",
    person: "Remove",
    leaves: (c, s) => {
      const gone = [
        c && counted("en", c, { one: "computer", other: "computers" }),
        s && counted("en", s, { one: "subscription", other: "subscriptions" }),
      ].filter(Boolean);
      return gone.length ? `${gone.join(" and ")} ${c + s === 1 ? "goes" : "go"}.` : "";
    },
    tasks: (n) => `Open tasks this person answers for: ${n}.`,
    working: (n) => `${counted("en", n, { one: "agent is", other: "agents are" })} working there now; work not handed in is lost.`,
  },
  ru: {
    title: "Исключить из команды",
    body: (name) => `${name} потеряет доступ на всех устройствах.`,
    kept: "История останется. Незавершённые задачи вместе со сделанной работой перейдут старпому.",
    confirm: "Исключить из команды",
    applying: "Исключение…",
    successor: "Новый старпом",
    choose: "Выберите агента",
    person: "Исключить",
    leaves: (c, s) => {
      const gone = [
        c && counted("ru", c, { one: "компьютер", few: "компьютера", other: "компьютеров" }),
        s && counted("ru", s, { one: "подписка", few: "подписки", other: "подписок" }),
      ].filter(Boolean);
      const one = gone.length === 1 && new Intl.PluralRules("ru").select(c + s) === "one";
      return gone.length ? `${one ? "Уйдёт" : "Уйдут"} ${gone.join(" и ")}.` : "";
    },
    tasks: (n) => `Открытых задач, за которые отвечает этот человек: ${n}.`,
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
    applying: "Removendo…",
    successor: "Novo imediato",
    choose: "Escolha um agente",
    person: "Remover",
    leaves: (c, s) => {
      const gone = [
        c && counted("pt-BR", c, { one: "computador", other: "computadores" }),
        s && counted("pt-BR", s, { one: "assinatura", other: "assinaturas" }),
      ].filter(Boolean);
      return gone.length ? `${c + s === 1 ? "Sai" : "Saem"} ${gone.join(" e ")}.` : "";
    },
    tasks: (n) => `Tarefas abertas pelas quais esta pessoa responde: ${n}.`,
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
  successors,
}: {
  name: string;
  /** F76: the first officer goes: the agents one of whom takes the place. */
  successors?: readonly { id: string; name: string }[];
  /** F101: a person goes, with what is theirs; `working`: agents busy on their computers now. */
  person?: { computers: number; subscriptions: number; working: number; tasks: number };
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: (successor?: string) => void;
}) {
  const t = useCopy(copy);
  const [successor, choose] = useState("");
  const second = person ? t.leaves(person.computers, person.subscriptions) : t.kept;
  return (
    <ConfirmWindow
      title={t.title}
      confirm={busy ? t.applying : person ? t.person : t.confirm}
      busy={busy}
      blocked={!!successors && !successor}
      onCancel={onCancel}
      onConfirm={() => onConfirm(successor || undefined)}
    >
      <p className={dialogStyles.consentMeta}>{t.body(name)}</p>
      {second && <p className={dialogStyles.consentMeta}>{second}</p>}
      {!!person?.tasks && <p className={dialogStyles.consentMeta}>{t.tasks(person.tasks)}</p>}
      {!!person?.working && <p className={dialogStyles.consentMeta}>{t.working(person.working)}</p>}
      {successors && (
        <Select
          aria-label={t.successor}
          value={successor}
          disabled={busy}
          options={[
            { value: "", label: `${t.successor}: ${t.choose}` },
            ...successors.map((m) => ({ value: m.id, label: `${t.successor}: ${m.name}` })),
          ]}
          onChange={choose}
        />
      )}
      {error && <Notice error>{error}</Notice>}
    </ConfirmWindow>
  );
}
