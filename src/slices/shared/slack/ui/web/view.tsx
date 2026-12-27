import { useState } from "react";
import { Button, CutFrame, MessengerPanel, Notice, Loading, messengerError, messengerStyles } from "#controls";
import type { Code } from "./client";
import { ENDPOINT } from "./connector";
import { useSlackText } from "./copy";
import { OwnerPanel } from "./owner";
import { useSlack, type SlackProps } from "./state";
import s from "./slack.module.css";

/** The person's own link: the button, the code to send in Slack, the confirmation and unlinking. */
export function SlackLink({ endpoint = ENDPOINT, paused = false }: SlackProps) {
  const t = useSlackText();
  const { data, error, busy, run } = useSlack(endpoint);
  const [code, setCode] = useState<Code | null>(null);
  const off = busy || paused;
  if (!data) return <Loading text={t.loading} error={error && messengerError(t.errors, error)} />;
  if (!data.app) return <p className={messengerStyles.muted}>{t.noApp}</p>;
  const link = data.link;
  return (
    <CutFrame as="section" className={messengerStyles.card} aria-label={t.title}>
      {link.state === "none" && (
        <>
          <Button variant="primary" disabled={off} onClick={() => void run((a) => a.issue()).then((next) => next && setCode(next))}>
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
          <Button variant="primary" disabled={off} onClick={() => void run((a) => a.confirm(link.slackId))}>
            {t.confirm(link.slackId)}
          </Button>
          <p className={messengerStyles.muted}>{t.confirmHint}</p>
          <Button disabled={off} onClick={() => void run((a) => a.unlink()).then(() => setCode(null))}>
            {t.unlink}
          </Button>
        </>
      )}
      {link.state === "linked" && (
        <>
          <p role="status">{t.linked}</p>
          <Button disabled={off} onClick={() => void run((a) => a.unlink()).then(() => setCode(null))}>
            {t.unlink}
          </Button>
        </>
      )}
      <Notice error>{messengerError(t.errors, error)}</Notice>
    </CutFrame>
  );
}

/** The panel of the service: the owner's setup. A person's own link is in their settings ({@link SlackLink}). */
export function ConnectPanel({ endpoint = ENDPOINT, paused = false }: SlackProps) {
  const t = useSlackText();
  return (
    <MessengerPanel title={t.title}>
      <OwnerPanel endpoint={endpoint} paused={paused} />
    </MessengerPanel>
  );
}

export default ConnectPanel;
