// Inline add-phone panel: simple Android USB/Wi-Fi steps, real detected choices, no modal and no serial input.
import { useState } from "react";
import { RefreshCw, Usb, Wifi } from "lucide-react";
import { Button, Field, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Candidate, Said } from "./book";
import type { Device, Registered } from "./client";
import { copy } from "./copy";
import s from "./addPhone.module.css";

export type AddPhoneProps = {
  devices?: Device[];
  candidates: Candidate[];
  registeredCount: number;
  busy: string;
  off: boolean;
  notice?: Said;
  onAdd: (ref: string, name: string) => Promise<Registered | undefined>;
  onRefresh: () => void;
  onDone: () => void;
};

function candidateLabel(c: Candidate) {
  const base = c.model || "Android";
  return c.order ? `${base} · ${c.order}` : base;
}

export function AddPhone({
  devices,
  candidates,
  registeredCount,
  busy,
  off,
  notice,
  onAdd,
  onRefresh,
  onDone,
}: AddPhoneProps) {
  const t = useCopy(copy);
  const [picked, setPicked] = useState("");
  const [lastRef, setLastRef] = useState("");
  const [customName, setCustomName] = useState<string | undefined>(undefined);
  const active = candidates.find((c) => c.ref === picked) ?? candidates[0];
  const name = customName ?? active?.model ?? "";
  const panelNotice =
    notice && (candidates.some((c) => c.ref === notice.id) || (notice.error && notice.id === lastRef))
      ? notice
      : undefined;
  const hasUnready = !!devices?.some((d) => d.status !== "device");
  const emptyText = hasUnready
    ? t.addWaitingAuth
    : devices && devices.length > 0 && registeredCount > 0
      ? t.addAllAdded
      : t.addNone;

  async function submit() {
    if (!active || off || !name.trim()) return;
    setLastRef(active.ref);
    const added = await onAdd(active.ref, name.trim());
    if (!added) return;
    setCustomName(undefined);
    setPicked("");
    onDone();
  }

  return (
    <section className={s.addPanel} aria-label={t.addPhoneTitle}>
      <h4>{t.addPhoneTitle}</h4>
      <ul className={s.steps}>
        <li>
          <Usb aria-hidden />
          <span>{t.addUsbStep}</span>
        </li>
        <li>
          <Wifi aria-hidden />
          <span>{t.addWifiStep}</span>
        </li>
      </ul>
      {active ? (
        <div className={s.addForm}>
          <fieldset className={s.choices}>
            <legend>{t.addChoose}</legend>
            {candidates.map((c) => {
              const selected = c.ref === active.ref;
              return (
                <label key={c.ref} className={s.choice} data-selected={selected}>
                  <input
                    type="radio"
                    name="phone-candidate"
                    checked={selected}
                    disabled={off}
                    onChange={() => setPicked(c.ref)}
                  />
                  <span className={s.choiceText}>
                    <strong>{candidateLabel(c)}</strong>
                    <small>
                      {c.wireless ? t.wireless : t.usb} · {c.remote ? t.addMachine : t.addHere}
                    </small>
                  </span>
                </label>
              );
            })}
          </fieldset>
          <Field label={t.addName} value={name} maxLength={80} onChange={(e) => setCustomName(e.target.value)} />
          <Notice error={panelNotice?.error}>{panelNotice?.text}</Notice>
          <div className={s.addActions}>
            <Button variant="primary" disabled={off || !name.trim()} onClick={() => void submit()}>
              {busy === active.ref ? t.adding : t.addPhone}
            </Button>
          </div>
        </div>
      ) : devices === undefined ? (
        <Notice>{t.waiting}</Notice>
      ) : (
        <div className={s.nextStep}>
          <p>{emptyText}</p>
          <Notice error={panelNotice?.error}>{panelNotice?.text}</Notice>
          <Button disabled={off} onClick={onRefresh}>
            <RefreshCw />
            {t.reload}
          </Button>
        </div>
      )}
    </section>
  );
}
