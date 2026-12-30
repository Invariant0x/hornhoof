import type { Feature } from "@contract";
import { useEffect, useState } from "react";
import { pollVisible, useResource } from "#api";
import { Button, CutFrame, MessengerPanel, Notice, Loading, messengerError, messengerStyles } from "#controls";
import { slack, type Code } from "./client";
import { useSlackText } from "./copy";
import { OwnerPanel } from "./owner";
import s from "./slack.module.css";

/** The person's own link: the button, the code to send in Slack, the confirmation and unlinking. */
export function SlackLink({ paused = false }: { paused?: boolean }) {
  const t = useSlackText();
  const { data, error, busy, run, reread } = useResource(slack.overview);
  const [code, setCode] = useState<Code | null>(null);
  const off = busy || paused;
  // Slack takes the code to the server, not to this page: while the code waits, the link is read again.
  const waiting = !!code && data?.link.state === "none";
  useEffect(() => (waiting ? pollVisible(5_000, reread) : undefined), [waiting]);
  if (!data) return <Loading text={t.loading} error={messengerError(t.errors, error)} />;
  if (!data.app) return <p className={messengerStyles.muted}>{t.noApp}</p>;
  const link = data.link;
  return (
    <CutFrame as="section" className={messengerStyles.card} aria-label={t.title}>
      {link.state === "none" && (
        <>
          <Button variant="primary" disabled={off} onClick={() => void run(slack.issue).then((next) => next && setCode(next))}>
            {t.link}
          </Button>
          {code && (
            <div className={s.code}>
              <p>{t.linkHint(code.instruction)}</p>
              <p className={messengerStyles.muted}>{t.expires}</p>
            </div>
          )}
        </>
      )}
      {link.state === "pending" && (
        <>
          <Button variant="primary" disabled={off} onClick={() => void run(() => slack.confirm(link.slackId))}>
            {t.confirm(link.slackId)}
          </Button>
          <p className={messengerStyles.muted}>{t.confirmHint}</p>
          <Button disabled={off} onClick={() => void run(slack.unlink).then(() => setCode(null))}>
            {t.unlink}
          </Button>
        </>
      )}
      {link.state === "linked" && (
        <>
          <p role="status">{t.linked}</p>
          <Button disabled={off} onClick={() => void run(slack.unlink).then(() => setCode(null))}>
            {t.unlink}
          </Button>
        </>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
    </CutFrame>
  );
}

/** The panel of the service: the owner's setup. A person's own link is in their settings ({@link SlackLink}). */
export function ConnectPanel({ paused = false }: Partial<Feature> & { paused?: boolean }) {
  const t = useSlackText();
  return (
    <MessengerPanel title={t.title}>
      <OwnerPanel paused={paused} />
    </MessengerPanel>
  );
}

export default ConnectPanel;
