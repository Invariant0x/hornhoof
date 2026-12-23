import { type ComponentProps, useLayoutEffect, useState } from "react";
import { Button, Notice, Window, dialogStyles } from "#controls";
import { useCopy } from "#locale";
import {
  ConsentDialog, consentWords, isStale, planConsent, refusalText,
  type ConsentPlan, type ConsentPorts,
} from "../../slices/shared/team-log/ui/web";

type Props = Omit<ComponentProps<typeof ConsentDialog>, "onConfirm"> & {
  meetingIds: readonly string[];
  ports: ConsentPorts;
  onConfirm: (plan: ConsentPlan) => void;
};

/** The host mounts one prompt per request id. A later roster change cannot revive a stale prompt. */
export function ActionConsent({ meetingIds, ports, onConfirm, ...dialog }: Props) {
  const words = useCopy(consentWords);
  const plan = planConsent(dialog.proposal, dialog.directory, meetingIds, ports);
  const [closed, setClosed] = useState<ConsentPlan>();
  const refusal = closed ?? (!dialog.busy && isStale(plan) ? plan : undefined);
  useLayoutEffect(() => {
    if (refusal && !closed) setClosed(refusal);
  }, [refusal, closed]);

  if (!refusal) return <ConsentDialog {...dialog} onConfirm={() => onConfirm(plan)} />;
  return (
    <Window title={words.staleTitle} size="note" onClose={dialog.onCancel}>
      <div className={dialogStyles.consent}>
        <Notice error>{refusalText(refusal, words, words.staleTitle)}</Notice>
        <div className={dialogStyles.consentActions}>
          <Button variant="primary" onClick={dialog.onCancel}>{words.closeStale}</Button>
        </div>
      </div>
    </Window>
  );
}
