import { ConfirmWindow, Switch } from "#controls";
import { useCopy } from "#locale";
import { useState } from "react";
import { Gamepad2 } from "lucide-react";
import { copy } from "./labels";

/** The models get other words either way, so nothing is written before the window is answered. */
export function GameMode({ on, busy, onChange }: { on: boolean; busy: boolean; onChange: (on: boolean) => Promise<void> }) {
  const t = useCopy(copy);
  const [asked, ask] = useState(false);
  return (
    <>
      <Switch checked={on} icon={<Gamepad2 aria-hidden />} disabled={busy} onClick={() => ask(true)}>
        {t.game}
      </Switch>
      {asked && (
        <ConfirmWindow title={on ? t.gameOffTitle : t.gameOnTitle} confirm={on ? t.gameOff : t.gameOn} busy={busy}
          onCancel={() => ask(false)} onConfirm={() => void onChange(!on).then(() => ask(false))}>
          <p>{on ? t.gameOffText : t.gameOnText}</p>
        </ConfirmWindow>
      )}
    </>
  );
}
