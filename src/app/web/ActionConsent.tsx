import { type ComponentProps, useEffect, useLayoutEffect, useRef, useState } from "react";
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

/** What an agent asks for simply happens, once per request id; the window is only for what could not: stale, paused
    or failed. */
export function ActionConsent({ meetingIds, ports, onConfirm, ...dialog }: Props) {
  const words = useCopy(consentWords);
  const plan = planConsent(dialog.proposal, dialog.directory, meetingIds, ports);
  const [closed, setClosed] = useState<ConsentPlan>();
  const refusal = closed ?? (!dialog.busy && isStale(plan) ? plan : undefined);
  useLayoutEffect(() => {
    if (refusal && !closed) setClosed(refusal);
  }, [refusal, closed]);

  const held = dialog.paused || Boolean(dialog.error);
  const applied = useRef(false);
  useEffect(() => {
    // Another one being applied is waited out: the host takes one at a time.
    if (refusal || held || dialog.busy || applied.current) return;
    applied.current = true;
    onConfirm(plan);
  });
  if (!refusal) return held ? <ConsentDialog {...dialog} onConfirm={() => onConfirm(plan)} /> : null;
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
