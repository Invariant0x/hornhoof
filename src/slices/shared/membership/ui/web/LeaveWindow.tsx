import { fillTemplate, useCopy } from "#locale";
import { ConfirmWindow, Notice } from "#controls";
import { copy } from "./copy";

type Props = { email: string; busy: boolean; refusal?: string; onCancel: () => void; onConfirm: () => void };

/** Signing out of this device is asked first. */
export function LeaveWindow({ email, refusal, ...asked }: Props) {
  const t = useCopy(copy);
  return (
    <ConfirmWindow title={t.leaveTitle} confirm={t.signOut} {...asked}>
      <p>{fillTemplate(t.leaveBack, { email })}</p>
      {refusal && <Notice error>{refusal}</Notice>}
    </ConfirmWindow>
  );
}
