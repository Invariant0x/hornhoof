import { useCopy } from "#locale";
import { ConfirmWindow } from "#controls";
import { copy } from "./copy";

type Props = { email: string; here: boolean; busy: boolean; onCancel: () => void; onConfirm: () => void };

/** Signing out of this device is asked first. `here`: the ship's own computer, where the link has to be opened. */
export function LeaveWindow({ email, here, ...asked }: Props) {
  const t = useCopy(copy);
  return (
    <ConfirmWindow title={t.leaveTitle} confirm={t.signOut} {...asked}>
      <p>{(here ? t.leaveBackHere : t.leaveBack).replace("{email}", email)}</p>
    </ConfirmWindow>
  );
}
