import { useCopy } from "#locale";
import { ConfirmWindow, Notice } from "#controls";
import { copy } from "./copy";

type Props = { email: string; here: boolean; busy: boolean; refusal?: string; onCancel: () => void; onConfirm: () => void };

/** Signing out of this device is asked first. `here`: the ship's own computer, where the link has to be opened. */
export function LeaveWindow({ email, here, refusal, ...asked }: Props) {
  const t = useCopy(copy);
  return (
    <ConfirmWindow title={t.leaveTitle} confirm={t.signOut} {...asked}>
      <p>{(here ? t.leaveBackHere : t.leaveBack).replace("{email}", email)}</p>
      {refusal && <Notice error>{refusal}</Notice>}
    </ConfirmWindow>
  );
}
