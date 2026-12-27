import { useEffect, useState, type ComponentType, type ReactNode, type SVGProps } from "react";
import { useCopy, type Copy } from "#locale";
import { errorCode, keepSame, left, pollVisible } from "#api";
import { Button, ButtonLink, CutFrame } from "./controls";
import s from "./messenger.module.css";

type Words = { incoming: (service: string, count: number) => string; outgoing: (service: string, count: number) => string };
const words: Copy<Words> = {
  en: {
    incoming: (v, n) => `Messages from ${v} not accepted yet: ${n}. Retrying automatically.`,
    outgoing: (v, n) => `Messages not sent to ${v} yet: ${n}. ${v} isn’t taking them; retrying automatically.`,
  },
  ru: {
    incoming: (v, n) => `Не принято из ${v}: ${n}. Повторяем сами.`,
    outgoing: (v, n) => `${v} не принимает сообщения: ${n}. Повторяем сами.`,
  },
  "pt-BR": {
    incoming: (v, n) => `Mensagens do ${v} não recebidas: ${n}. Tentamos de novo sozinhos.`,
    outgoing: (v, n) => `O ${v} não aceita mensagens: ${n}. Tentamos de novo sozinhos.`,
  },
};

/**
 * The phrases both messengers say the same way, with the messenger's own name in them. Each slice spreads them
 * into its dictionary and writes only what it says differently.
 */
export function messengerWords(service: string) {
  const confirm = (verb: string) => (name: string, id: string | number) => `${verb} ${service} ${name} / id ${id}`;
  return {
    en: {
      loading: "Loading…",
      inSettings: "Link your own account in your settings.",
      tokenHint: "Stored only in the private folder of this computer. Never shown again.",
      confirm: confirm("Confirm"),
      unlink: "Unlink",
      repeat: `Move to ${service}`,
      repeated: "Moved. New groups and agents are added by themselves.",
      open: `Open ${service}`,
      people: "Linked people",
      revoke: "Revoke",
      errors: { storage_unavailable: "Storage is unavailable.", failed: "Something went wrong." },
    },
    ru: {
      loading: "Загрузка…",
      inSettings: "Свой аккаунт привязывается в настройках.",
      tokenHint: "Хранится только в закрытой папке этого компьютера. Больше не показывается.",
      confirm: confirm("Подтвердить"),
      unlink: "Отвязать",
      repeat: `Перенести в ${service}`,
      repeated: "Перенесено. Новые группы и агенты добавятся сами.",
      open: `Открыть ${service}`,
      people: "Привязанные люди",
      revoke: "Отозвать",
      errors: { storage_unavailable: "Хранилище недоступно.", failed: "Что-то пошло не так." },
    },
    "pt-BR": {
      loading: "Carregando…",
      inSettings: "Vincule a sua conta nas suas configurações.",
      tokenHint: "Guardado só na pasta privada deste computador. Não é mostrado de novo.",
      confirm: confirm("Confirmar"),
      unlink: "Desvincular",
      repeat: `Mover para o ${service}`,
      repeated: "Movido. Novos grupos e agentes são adicionados sozinhos.",
      open: `Abrir o ${service}`,
      people: "Pessoas vinculadas",
      revoke: "Revogar",
      errors: { storage_unavailable: "Armazenamento indisponível.", failed: "Algo deu errado." },
    },
  };
}

/** The words of a failure, or of a state named by its code. */
export function messengerError(errors: Record<string, string>, of: unknown): string | null {
  if (!of) return null;
  const code = typeof of === "string" ? of : errorCode(of);
  return errors[code] ?? errors.failed ?? code;
}

/** What the Centre of communication draws for a messenger: a button with the mark, the name and a state. */
export type Connector = Readonly<{
  id: "telegram" | "slack";
  label: string;
  Logo: ComponentType<SVGProps<SVGSVGElement>>;
  /** `setup`: it does not work yet and only the captain sees it, to open the setup. */
  state: "setup" | "ready" | "linked" | "error";
  open: () => void;
}>;

/** The overview of a messenger for its connector, read again every half a minute while the page is seen; a refusal is nothing to show.
    `load` is one and the same function on every render. */
export function useMessengerOverview<T>(load: (signal: AbortSignal) => Promise<T>, paused: boolean): T | undefined {
  const [overview, setOverview] = useState<T>();
  useEffect(
    () =>
      pollVisible(30_000, async (signal) => {
        const next = await load(signal).catch(() => undefined);
        if (!left(signal)) setOverview(keepSame<T | undefined>(next));
      }),
    [load, paused],
  );
  return overview;
}

export type MessengerCardProps = {
  /** The messenger's own name, as in «Slack». */
  service: string;
  /** The heading of the card: its bot or app. */
  heading: string;
  /** Every button that changes something is off. */
  off: boolean;
  /** The line of the connected bot or app; `null` while there is none, then `connect` is shown. */
  connected: { line: string; disconnect: string; onDisconnect: () => void } | null;
  connect: ReactNode;
  /** The one press that moves the Centre of communication there; `null` once pressed or with nothing to press. */
  move?: { label: string; hint: string; onMove: () => void } | null;
  /** After the move: the way there stands where the button stood. */
  done: { href: string; open: string; line: string | null } | null;
  /** What this messenger alone has to say: states, what is lacking, refusals. */
  children?: ReactNode;
  stuck: { incoming: number; outgoing: number };
  people?: {
    heading: string;
    hint: string;
    revoke: string;
    list: { id: string; line: string }[];
    onRevoke: (id: string) => void;
  };
};

function People(p: NonNullable<MessengerCardProps["people"]> & { off: boolean }) {
  return (
    <>
      <h3>{p.heading}</h3>
      <p className={s.muted}>{p.hint}</p>
      <ul className={s.list}>
        {p.list.map((person) => (
          <li key={person.id} className={s.row}>
            <span>{person.line}</span>
            <Button disabled={p.off} onClick={() => p.onRevoke(person.id)}>
              {p.revoke}
            </Button>
          </li>
        ))}
      </ul>
    </>
  );
}

/** The page of one messenger: its title over what the slice says of it. */
export function MessengerPanel({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className={s.panel}>
      <h2>{title}</h2>
      {children}
    </div>
  );
}

/** The owner's card of a messenger: the same picture for every one of them. */
export function MessengerCard(p: MessengerCardProps) {
  const t = useCopy(words);
  return (
    <CutFrame as="section" className={s.card} aria-label={p.heading}>
      <h3>{p.heading}</h3>
      {p.connected ? (
        <div className={s.row}>
          <span>{p.connected.line}</span>
          <Button disabled={p.off} onClick={p.connected.onDisconnect}>
            {p.connected.disconnect}
          </Button>
        </div>
      ) : (
        p.connect
      )}
      {p.move && (
        <>
          <Button variant="primary" disabled={p.off} onClick={p.move.onMove}>
            {p.move.label}
          </Button>
          <p className={s.muted}>{p.move.hint}</p>
        </>
      )}
      {p.done && (
        <>
          {p.done.href && <ButtonLink href={p.done.href}>{p.done.open}</ButtonLink>}
          {p.done.line && (
            <p className={s.muted} role="status">
              {p.done.line}
            </p>
          )}
        </>
      )}
      {p.children}
      {p.stuck.incoming > 0 && <p className={s.warn}>{t.incoming(p.service, p.stuck.incoming)}</p>}
      {p.stuck.outgoing > 0 && <p className={s.warn}>{t.outgoing(p.service, p.stuck.outgoing)}</p>}
      {p.people && <People {...p.people} off={p.off} />}
    </CutFrame>
  );
}
