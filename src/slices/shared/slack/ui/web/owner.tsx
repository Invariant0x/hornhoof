import { useState } from "react";
import { MessengerCard, Notice, SecretForm, messengerError, messengerStyles } from "#controls";
import { useLocale } from "#locale";
import type { Admin } from "./client";
import { useSlackText } from "./copy";
import { useSlack } from "./state";

// Slack opens the creation of the app with all of this filled in: the owner presses Create and installs it.
const MANIFEST = {
  display_information: { name: "Hornhoof" },
  features: {
    app_home: { messages_tab_enabled: true, messages_tab_read_only_enabled: false },
    bot_user: { display_name: "Hornhoof" },
  },
  oauth_config: {
    scopes: {
      bot: ["chat:write", "im:history", "im:read", "im:write", "groups:history", "groups:read", "groups:write", "groups:write.invites", "files:read", "files:write", "reactions:read"],
    },
  },
};
export const CREATE_APP = `https://api.slack.com/apps?new_app=1&manifest_json=${encodeURIComponent(JSON.stringify(MANIFEST))}`;

/** Messages that may or may not be in Slack: they are not sent again by themselves. */
export function Unknown({ list }: { list: Admin["unknown"] }) {
  const t = useSlackText();
  const { language } = useLocale();
  return list.map((m) => (
    <p key={m.id} className={messengerStyles.warn}>
      {t.unknown(m.to, new Date(m.at).toLocaleString(language, { dateStyle: "short", timeStyle: "short" }), m.text)}
    </p>
  ));
}

/** The owner's setup: the app and its token, the move to Slack, linked people and the queue. */
export function OwnerPanel({ endpoint, paused }: { endpoint: string; paused: boolean }) {
  const t = useSlackText();
  const { language } = useLocale();
  const { data, error, busy, run } = useSlack(endpoint);
  const [moving, setMoving] = useState(false);
  const admin = data?.admin;
  if (!data) return null;
  if (!admin) return <p className={messengerStyles.muted}>{t.inSettings}</p>;
  const off = busy || paused;
  const connected = !!data.app && admin.tokenStored && data.status !== "token_revoked";
  const move = () => {
    setMoving(true);
    void run((a) => a.repeat(language)).then(() => setMoving(false));
  };
  const moved = !!data.app && data.sending && !moving;
  return (
    <MessengerCard
      service="Slack"
      heading={t.app}
      off={off}
      connected={
        connected
          ? { line: t.connected(data.app!.team, data.app!.botName), disconnect: t.disconnect, onDisconnect: () => void run((a) => a.disconnect()) }
          : null
      }
      connect={
        <>
          <a href={CREATE_APP} target="_blank" rel="noopener noreferrer">
            {t.create}
          </a>
          <p className={messengerStyles.muted}>{t.createHint}</p>
          <SecretForm
            label={t.token}
            hint={t.tokenHint}
            submit={t.connect}
            disabled={off || !admin.privateStorage}
            onSubmit={(value) => void run((a) => a.connect(value))}
          />
          {!admin.privateStorage && <p className={messengerStyles.warn}>{messengerError(t.errors, "slack_private_storage_missing")}</p>}
        </>
      }
      move={data.app && !data.sending ? { label: t.repeat, hint: t.repeatHint, onMove: move } : null}
      done={moved ? { href: data.app!.url, open: t.open, line: admin.refused.length === 0 ? t.repeated : null } : null}
      stuck={admin.stuck}
      people={{
        heading: t.people,
        hint: t.inSettings,
        revoke: t.revoke,
        list: admin.links.map((l) => ({ id: l.memberId, line: l.name })),
        onRevoke: (id) => void run((a) => a.revoke(id)),
      }}
    >
      {data.status !== "running" && data.status !== "idle" && <p className={messengerStyles.warn}>{messengerError(t.errors, data.status)}</p>}
      {!data.ready && <p className={messengerStyles.muted}>{t.notReady}</p>}
      {moving && <p role="status">{t.moving}</p>}
      {admin.noFiles && <p className={messengerStyles.warn}>{t.noFiles}</p>}
      {moved && (
        <>
          {admin.links.length === 0 && <p className={messengerStyles.warn}>{t.nobody}</p>}
          {admin.refused.map((r) => (
            <p key={`${r.name} ${r.reason}`} className={messengerStyles.warn}>
              {t.refused(r.name, t.why(r.reason))}
            </p>
          ))}
        </>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
      {admin.channels
        .filter((c) => c.reason !== "working")
        .map((c) => (
          <p key={c.channelId} className={messengerStyles.warn}>
            #{c.name}: {messengerError(t.errors, c.reason)}
          </p>
        ))}
      <Unknown list={admin.unknown} />
    </MessengerCard>
  );
}
