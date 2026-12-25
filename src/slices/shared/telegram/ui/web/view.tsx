import { useState } from "react";
import type { Feature } from "@contract";
import { Button, CutFrame, Field, MessengerCard, MessengerPanel, Notice, SecretForm, Loading, messengerError, messengerStyles } from "#controls";
import { useResource } from "#api";
import { client } from "./client";
import { useTelegramText } from "./copy";
import s from "./telegram.module.css";

export const ENDPOINT = "/api/shared/telegram";

export type TelegramProps = Partial<Feature> & {
  /** Company pause: every button that changes something is off. */
  paused?: boolean;
};

/** The overview of the slice and its actions, by the shared `useResource` of `#api`. */
function useTelegram(endpoint: string) {
  return useResource(client(endpoint), (api) => api.overview(), endpoint);
}

/** The «Telegram» field of a person's card: their own, or anyone's for the owner. The bot knows a person by it. */
export function TelegramNick({ endpoint = ENDPOINT, member, paused = false }: TelegramProps & { member?: string }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  const [typed, setTyped] = useState<string>();
  if (!data) return member ? null : <Loading text={t.loading} error={error && messengerError(t.errors, error)} />;
  const id = member ?? data.me;
  const mine = id === data.me;
  if (!mine && !data.admin) return null;
  const saved = mine ? { nick: data.nick, linked: data.linked } : (data.admin?.people[id] ?? { nick: "", linked: false });
  const off = busy || paused;
  return (
    <CutFrame as="section" className={messengerStyles.card} aria-label="Telegram">
      <form
        className={s.nick}
        onSubmit={(event) => {
          event.preventDefault();
          void run((a) => a.nick(id, typed ?? saved.nick)).then((done) => done !== null && setTyped(undefined));
        }}
      >
        <Field label="Telegram" placeholder="@nick" disabled={off} value={typed ?? (saved.nick && `@${saved.nick}`)} onChange={(event) => setTyped(event.currentTarget.value)} />
        <Button type="submit" disabled={off || typed === undefined}>
          {t.save}
        </Button>
      </form>
      {saved.nick && !saved.linked && data.bot && (
        <a href={`https://t.me/${data.bot.username}`} target="_blank" rel="noopener noreferrer">
          {t.openBot}
        </a>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
    </CutFrame>
  );
}

/** The owner's setup: the bot, the move to Telegram and the linked people. */
function OwnerPanel({ endpoint, paused }: { endpoint: string; paused: boolean }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  const admin = data?.admin;
  if (!data) return null;
  if (!admin) return <p className={messengerStyles.muted}>{t.inSettings}</p>;
  const off = busy || paused;
  const bot = data.bot;
  const made = !!bot && !admin.lacking && admin.groups.some((g) => g.topics > 0);
  return (
    <MessengerCard
      service="Telegram"
      heading={t.bot}
      off={off}
      connected={
        bot && admin.tokenStored && data.status !== "token_revoked"
          ? { line: `@${bot.username}`, disconnect: t.disconnect, onDisconnect: () => void run((a) => a.disconnect()) }
          : null
      }
      connect={
        <SecretForm
          label={t.token}
          hint={t.tokenHint}
          submit={t.connect}
          disabled={off}
          onSubmit={(value) => void run((a) => a.connect(value))}
        />
      }
      done={made ? { href: `https://t.me/${bot.username}`, open: t.open, line: null } : null}
      stuck={admin.stuck}
    >
      {data.status !== "running" && data.status !== "idle" && <p className={messengerStyles.warn}>{messengerError(t.errors, data.status)}</p>}
      {!data.ready && <p className={messengerStyles.muted}>{t.notReady}</p>}
      {bot && admin.lacking && (
        <>
          <ol>
            <li>{t.makeGroup}</li>
            <li>
              <a href={`https://t.me/${bot.username}?startgroup&admin=manage_topics+restrict_members`} target="_blank" rel="noopener noreferrer">
                {t.addBot}
              </a>
            </li>
          </ol>
          <p className={messengerStyles.muted}>{t.groupHint}</p>
          <p className={messengerStyles.warn}>{messengerError(t.errors, admin.lacking)}</p>
        </>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
      {admin.stillInGroup.map((name) => (
        <p key={name} className={messengerStyles.warn}>
          {t.stillInGroup.replace("{name}", name)}
        </p>
      ))}
      {bot &&
        admin.groups
          .filter((g) => g.blocked)
          .map((g) => (
            <p key={g.chatId} className={messengerStyles.warn}>
              {g.title}: {messengerError(t.errors, g.blocked)}
            </p>
          ))}
    </MessengerCard>
  );
}

/** The panel of the service: the owner's setup. A person's own nick is in their settings and card ({@link TelegramNick}). */
export function ConnectPanel({ endpoint = ENDPOINT, paused = false }: TelegramProps) {
  const t = useTelegramText();
  return (
    <MessengerPanel title={t.title}>
      <OwnerPanel endpoint={endpoint} paused={paused} />
    </MessengerPanel>
  );
}

export default function View(props: TelegramProps) {
  return <ConnectPanel {...props} />;
}
