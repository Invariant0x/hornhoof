import { useState } from "react";
import type { Feature } from "@contract";
import { Button, CutFrame, MessengerCard, Notice, SecretForm, Loading } from "#controls";
import { useResource } from "#api";
import { client, type Code } from "./client";
import { errorText, useTelegramText } from "./copy";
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

/** The person's own link: button, code with a deep link, confirmation and unlinking. */
export function TelegramLink({ endpoint = ENDPOINT, paused = false }: TelegramProps) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  const [code, setCode] = useState<Code | null>(null);
  const off = busy || paused;
  if (!data) return <Loading text={t.loading} error={error && errorText(t, error)} />;
  if (!data.bot) return <p className={s.muted}>{t.noBot}</p>;
  const link = data.link;
  return (
    <CutFrame as="section" className={s.card} aria-label={t.title}>
      {link.state === "none" && (
        <>
          <Button variant="primary" disabled={off} onClick={() => void run((a) => a.issue()).then(setCode)}>
            {t.link}
          </Button>
          {code && (
            <div className={s.code}>
              <p>{t.linkHint}</p>
              <a href={code.deepLink} target="_blank" rel="noopener noreferrer">
                {t.openTelegram}
              </a>
              <p>
                {t.codeLabel} <code>/start {code.code}</code>
              </p>
              <p className={s.muted}>{t.expires}</p>
            </div>
          )}
        </>
      )}
      {link.state === "pending" && (
        <>
          <Button variant="primary" disabled={off} onClick={() => void run((a) => a.confirm(link.telegramId))}>
            {link.telegramUsername ? t.confirmNamed(link.telegramName || "—", link.telegramUsername) : t.confirm(link.telegramName || "—", link.telegramId)}
          </Button>
          <p className={s.muted}>{t.confirmHint}</p>
          <Button disabled={off} onClick={() => void run((a) => a.unlink())}>
            {t.unlink}
          </Button>
        </>
      )}
      {link.state === "linked" && (
        <>
          <p role="status">{t.linked(link.telegramName)}</p>
          <p className={s.muted}>{t.answerHint}</p>
          <Button disabled={off} onClick={() => void run((a) => a.unlink())}>
            {t.unlink}
          </Button>
        </>
      )}
      <Notice error>{errorText(t, error)}</Notice>
    </CutFrame>
  );
}

/** The owner's setup: the bot, the move to Telegram and the linked people. */
function OwnerPanel({ endpoint, paused }: { endpoint: string; paused: boolean }) {
  const t = useTelegramText();
  const { data, error, busy, run } = useTelegram(endpoint);
  const admin = data?.admin;
  if (!data) return null;
  if (!admin) return <p className={s.muted}>{t.inSettings}</p>;
  const off = busy || paused;
  const bot = data.bot;
  const moved = !!bot && admin.moved && !admin.lacking;
  return (
    <MessengerCard
      service="Telegram"
      heading={t.bot}
      off={off}
      connected={
        bot && admin.tokenStored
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
      move={bot && !admin.moved ? { label: t.repeat, hint: t.repeatHint, onMove: () => void run((a) => a.repeat()) } : null}
      done={moved ? { href: `https://t.me/${bot.username}`, open: t.open, line: t.repeated } : null}
      stuck={admin.stuck}
      people={{
        heading: t.people,
        hint: t.inSettings,
        revoke: t.revoke,
        list: admin.links.map((l) => ({ id: l.memberId, line: l.account ? `${l.name} · ${l.account}` : l.name })),
        onRevoke: (id) => void run((a) => a.revoke(id)),
      }}
    >
      {data.status !== "running" && data.status !== "idle" && <p className={s.warn}>{errorText(t, data.status)}</p>}
      {!data.ready && <p className={s.muted}>{t.notReady}</p>}
      {bot && admin.moved && admin.lacking && (
        <>
          <ol>
            <li>{t.makeGroup}</li>
            <li>
              <a href={`https://t.me/${bot.username}?startgroup&admin=manage_topics`} target="_blank" rel="noopener noreferrer">
                {t.addBot}
              </a>
            </li>
          </ol>
          <p className={s.muted}>{t.repeatHint}</p>
          <p className={s.warn}>{errorText(t, admin.lacking)}</p>
        </>
      )}
      <Notice error>{errorText(t, error)}</Notice>
      {admin.groups
        .filter((g) => g.blocked)
        .map((g) => (
          <p key={g.chatId} className={s.warn}>
            {g.title}: {errorText(t, g.blocked)}
          </p>
        ))}
    </MessengerCard>
  );
}

/** The panel of the service: the owner's setup. A person's own link is in their settings ({@link TelegramLink}). */
export function ConnectPanel({ endpoint = ENDPOINT, paused = false }: TelegramProps) {
  const t = useTelegramText();
  return (
    <div className={s.panel}>
      <h2>{t.title}</h2>
      <OwnerPanel endpoint={endpoint} paused={paused} />
    </div>
  );
}

export default function View(props: TelegramProps) {
  return <ConnectPanel {...props} />;
}
