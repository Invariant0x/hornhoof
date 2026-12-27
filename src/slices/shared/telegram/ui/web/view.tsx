import { useState } from "react";
import type { Feature } from "@contract";
import { Button, CutFrame, Field, MessengerCard, MessengerPanel, Notice, SecretForm, Loading, messengerError, messengerStyles } from "#controls";
import { useResource } from "#api";
import { client, type Overview } from "./client";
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

type NickFormProps = {
  data: Overview;
  error: string | null;
  busy: boolean;
  run: <T>(send: (a: ReturnType<typeof client>) => Promise<T>) => Promise<T | null>;
  member?: string;
  paused: boolean;
  showError?: boolean;
};

function NickForm({ data, error, busy, run, member, paused, showError = true }: NickFormProps) {
  const t = useTelegramText();
  const [typed, setTyped] = useState<string>();
  const id = member ?? data.me;
  const mine = id === data.me;
  if (!mine && !data.admin) return null;
  const saved = mine ? data.nick : (data.admin?.people[id] ?? "");
  const off = busy || paused;
  return (
    <CutFrame as="section" className={messengerStyles.card} aria-label="Telegram">
      <form
        className={s.nick}
        onSubmit={(event) => {
          event.preventDefault();
          void run((a) => a.nick(id, typed ?? saved)).then((done) => {
            if (done !== null) setTyped(undefined);
          });
        }}
      >
        <Field
          label="Telegram"
          placeholder="@nick"
          disabled={off}
          value={typed ?? (saved && `@${saved}`)}
          onChange={(event) => setTyped(event.currentTarget.value)}
        />
        <Button type="submit" disabled={off || typed === undefined}>
          {t.save}
        </Button>
      </form>
      {saved && data.bot && data.status !== "token_revoked" && (
        <a href={`https://t.me/${data.bot.username}?start=ship`} target="_blank" rel="noopener noreferrer">
          {t.openBot}
        </a>
      )}
      {showError && <Notice error>{messengerError(t.errors, error)}</Notice>}
    </CutFrame>
  );
}

/** The «Telegram» field of a person's card: their own, or anyone's for the owner. The bot knows a person by it. */
export function TelegramNick({ endpoint = ENDPOINT, member, paused = false }: TelegramProps & { member?: string }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  if (!data) return member ? (error ? <Notice error>{messengerError(t.errors, error)}</Notice> : null) : <Loading text={t.loading} error={error && messengerError(t.errors, error)} />;
  return <NickForm data={data} error={error} busy={busy} run={run} member={member} paused={paused} />;
}

/** The owner's setup: the bot, the move to Telegram and the linked people. */
function OwnerPanel({ endpoint, paused }: { endpoint: string; paused: boolean }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  const admin = data?.admin;
  if (!data) return error ? <Notice error>{messengerError(t.errors, error)}</Notice> : null;
  if (!admin) return <p className={messengerStyles.muted}>{t.inSettings}</p>;
  const off = busy || paused;
  const bot = data.bot;
  const activeBot = bot && data.status !== "token_revoked" ? bot : null;
  const made = !!activeBot && !admin.lacking && admin.groups.some((g) => g.topics > 0);
  return (
    <MessengerCard
      service="Telegram"
      heading={t.bot}
      off={off}
      connected={
        activeBot
          ? { line: `@${activeBot.username}`, disconnect: t.disconnect, onDisconnect: () => void run((a) => a.disconnect()) }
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
      done={made && activeBot ? { href: `https://t.me/${activeBot.username}`, open: t.open, line: null } : null}
      stuck={admin.stuck}
    >
      {bot && data.status !== "running" && data.status !== "idle" && (
        <p className={messengerStyles.warn}>{messengerError(t.errors, data.status)}</p>
      )}
      {activeBot && admin.lacking && (
        <>
          <NickForm data={data} error={error} busy={busy} run={run} paused={paused} showError={false} />
          <p className={messengerStyles.warn}>{messengerError(t.errors, admin.lacking)}</p>
        </>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
      {bot &&
        admin.stillInGroup.map((name, i) => (
          <p key={`${name}\0${i}`} className={messengerStyles.warn}>
            {t.stillInGroup.replace("{name}", name)}
          </p>
        ))}
      {activeBot &&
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

export default ConnectPanel;
