import type { Feature } from "@contract";
import { useEffect, useState } from "react";
import { Button, CutFrame, Field, MessengerCard, MessengerPanel, Notice, SecretForm, Loading, messengerError, messengerStyles } from "#controls";
import { pollVisible, useResource } from "#api";
import { telegram, type Overview } from "./client";
import { useTelegramText } from "./copy";
import s from "./telegram.module.css";

type NickFormProps = Pick<ReturnType<typeof useResource<Overview>>, "error" | "busy" | "run"> & {
  data: Overview;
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
          void run(() => telegram.nick(id, typed ?? saved)).then((done) => {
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
export function TelegramNick({ member, paused = false }: { member?: string; paused?: boolean }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useResource(telegram.overview);
  if (!data) return member ? (error ? <Notice error>{messengerError(t.errors, error)}</Notice> : null) : <Loading text={t.loading} error={messengerError(t.errors, error)} />;
  return <NickForm data={data} error={error} busy={busy} run={run} member={member} paused={paused} />;
}

/** The owner's setup: the bot, the move to Telegram and the linked people. */
function OwnerPanel({ paused }: { paused: boolean }) {
  const t = useTelegramText();
  const { data, error, busy, run, reread } = useResource(telegram.overview);
  const admin = data?.admin;
  const bot = data?.bot ?? null;
  const activeBot = bot && data?.status !== "token_revoked" ? bot : null;
  // Done: the bot is connected, the captain pressed Start and nothing is lacking.
  const made = !!activeBot && !!admin && !admin.lacking && !!data?.linked;
  const waiting = !paused && !!activeBot && !!admin && (!made || data?.status !== "running" || admin.stillInGroup.length > 0);
  useEffect(() => (waiting ? pollVisible(5_000, reread) : undefined), [waiting]);
  if (!data) return error ? <Notice error>{messengerError(t.errors, error)}</Notice> : null;
  if (!admin) return <p className={messengerStyles.muted}>{t.inSettings}</p>;
  const off = busy || paused;
  return (
    <MessengerCard
      service="Telegram"
      heading={t.bot}
      off={off}
      connected={
        activeBot
          ? { line: `@${activeBot.username}`, disconnect: t.disconnect, onDisconnect: () => void run(telegram.disconnect) }
          : null
      }
      connect={
        <SecretForm
          label={t.token}
          hint={t.tokenHint}
          submit={t.connect}
          disabled={off}
          onSubmit={(value) => void run(() => telegram.connect(value))}
        />
      }
      done={made && activeBot ? { href: `https://t.me/${activeBot.username}`, open: t.open, line: null } : null}
    >
      {bot && data.status !== "running" && data.status !== "idle" && (
        <p className={messengerStyles.warn}>{messengerError(t.errors, data.status)}</p>
      )}
      {activeBot && !made && <NickForm data={data} error={error} busy={busy} run={run} paused={paused} showError={false} />}
      {activeBot && admin.lacking && <p className={messengerStyles.warn}>{messengerError(t.errors, admin.lacking)}</p>}
      <Notice error>{messengerError(t.errors, error)}</Notice>
      {bot &&
        admin.stillInGroup.map((name, i) => (
          <p key={`${name}\0${i}`} className={messengerStyles.warn}>
            {t.stillInGroup.replace("{name}", name)}
          </p>
        ))}
    </MessengerCard>
  );
}

/** The panel of the service: the owner's setup. A person's own nick is in their settings and card ({@link TelegramNick}). */
export function ConnectPanel({ paused = false }: Partial<Feature> & { paused?: boolean }) {
  const t = useTelegramText();
  return (
    <MessengerPanel title={t.title}>
      <OwnerPanel paused={paused} />
    </MessengerPanel>
  );
}

export default ConnectPanel;
