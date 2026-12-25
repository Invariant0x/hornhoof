import { useState, type ReactNode } from "react";
import { useCopy } from "#locale";
import { Button } from "./controls";
import { Window } from "./Window";
import dialog from "./dialog.module.css";

const words = { en: { cancel: "Cancel" }, ru: { cancel: "Отмена" }, "pt-BR": { cancel: "Cancelar" } };

type Asked = { confirm: string; busy: boolean; onCancel: () => void; onConfirm: () => void; blocked?: boolean };

/** «Cancel», then the dangerous button: one order everywhere. `blocked` is something still to be chosen. */
function Answers({ confirm, busy, blocked = false, onCancel, onConfirm }: Asked) {
  const t = useCopy(words);
  return (
    <>
      <Button variant="ghost" disabled={busy} onClick={onCancel}>
        {t.cancel}
      </Button>
      <Button variant="danger" disabled={busy || blocked} onClick={onConfirm}>
        {confirm}
      </Button>
    </>
  );
}

/** A confirmation in a window: what goes away is `children`. While `busy` it neither closes nor repeats. */
export function ConfirmWindow({ title, children, ...asked }: Asked & { title: string; children: ReactNode }) {
  return (
    <Window size="note" title={title} onClose={asked.busy ? () => {} : asked.onCancel}>
      <div className={dialog.consent}>
        {children}
        <div className={dialog.consentActions}>
          <Answers {...asked} />
        </div>
      </div>
    </Window>
  );
}

/** A confirmation in place: `children` is the row with the button that calls `ask`; asked, the row gives way to
 * the question and its two answers. */
export function ConfirmInline({ question, confirm, busy, onConfirm, children }: {
  question?: string;
  confirm: string;
  busy: boolean;
  onConfirm: () => void;
  children: (ask: () => void) => ReactNode;
}) {
  const [asked, set] = useState(false);
  if (!asked) return children(() => set(true));
  return (
    <>
      {question && <span>{question}</span>}
      <Answers confirm={confirm} busy={busy} onCancel={() => set(false)} onConfirm={onConfirm} />
    </>
  );
}
