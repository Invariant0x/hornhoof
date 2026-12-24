import { api } from "#api";
import { Button, Notice, Window, dialogStyles } from "#controls";
import { useCopy } from "#locale";
import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { copy } from "./labels";
import { SettingSwitch } from "./SettingSwitch";
import s from "./settings.module.css";

/** F96: what the installation knows of new versions. */
export type Update = {
  current: string;
  available: string | null;
  fullInstall: boolean;
  auto: boolean;
  installing: boolean;
  waiting: boolean;
  error: string | null;
};
type Choice = { auto?: boolean; install?: boolean };
const address = "/api/shared/settings/update";

/** Asked again every half minute: a restart into another version shows here, and the page loads that version's own. */
function useUpdate() {
  const [update, set] = useState<Update | null>(null);
  const [refused, refuse] = useState<Choice>();
  const first = useRef<string>(undefined);
  const latest = useRef(0);
  const ask = useCallback(async () => {
    const mine = ++latest.current;
    try {
      const next = await api<Update | null>(address);
      // An answer that a later question has overtaken would put the state from before a choice back.
      if (mine !== latest.current) return;
      if (next) {
        first.current ??= next.current;
        if (first.current !== next.current) location.reload();
      }
      set(next);
    } catch {
      // The server is away for a restart, or this person may not ask: what was known stays.
    }
  }, []);
  useEffect(() => {
    void ask();
    const timer = setInterval(() => void ask(), 30_000);
    return () => clearInterval(timer);
  }, [ask]);
  const choose = async (choice: Choice) => {
    try {
      await api(address, { method: "POST", body: JSON.stringify(choice) });
      refuse(undefined);
    } catch {
      refuse(choice);
    }
    await ask();
  };
  // A refused install reads as any install that failed, so both places say it through the offer. One whose
  // answer was lost but which began is not refused.
  const shown = update && refused?.install && !update.installing && !update.waiting ? { ...update, error: "install_refused" } : update;
  return { update: shown, autoRefused: refused?.auto !== undefined, choose };
}

/** What can be done about an offered version. `later` stands beside the button while there is one to press. */
export function UpdateOffer({ update, install, later }: { update: Update; install: () => void; later?: ReactNode }) {
  const t = useCopy(copy);
  if (!update.available) return null;
  const busy = update.installing ? t.updating : update.waiting ? t.updateWaiting : undefined;
  const button = !update.fullInstall && !busy && (
    <Button type="button" variant="primary" onClick={install}>
      {t.updateNow}
    </Button>
  );
  return (
    <>
      {update.error && <Notice error>{update.error === "update_failed" ? t.updateFailed : t.updateError}</Notice>}
      {update.fullInstall && <Notice>{t.fullInstall}</Notice>}
      {!update.fullInstall && busy && <p role="status" className={dialogStyles.consentMeta}>{busy}</p>}
      {later && !busy ? (
        <div className={dialogStyles.consentActions}>
          {later}
          {button}
        </div>
      ) : (
        button
      )}
    </>
  );
}

/** The lines of the settings: the switch, the version and, when there is one, what is on offer. */
export function UpdateLines({ update, autoRefused, choose }: {
  update: Update;
  autoRefused?: boolean;
  choose: (choice: Choice) => unknown;
}) {
  const t = useCopy(copy);
  return (
    <div className={s.general}>
      <SettingSwitch checked={update.auto} icon={<RefreshCw aria-hidden />}
        onClick={() => void choose({ auto: !update.auto })}>
        {t.autoUpdate}
      </SettingSwitch>
      {autoRefused && <Notice error>{t.failed}</Notice>}
      <p>
        {t.installed} {update.current}
        {update.available && ` · ${t.offered} ${update.available}`}
      </p>
      <UpdateOffer update={update} install={() => void choose({ install: true })} />
    </div>
  );
}

export function UpdateSettings() {
  const { update, autoRefused, choose } = useUpdate();
  return update && <UpdateLines update={update} autoRefused={autoRefused} choose={choose} />;
}

/** The window «update now or later», once for each version; none while the installation updates by itself. */
export function UpdateWindow() {
  const t = useCopy(copy);
  const { update, choose } = useUpdate();
  const [later, putOff] = useState<string>();
  if (!update?.available || update.auto || update.available === later) return null;
  const version = update.available;
  return (
    <Window title={t.updateTitle} onClose={() => putOff(version)} size="note">
      <div className={dialogStyles.consent}>
        <p className={dialogStyles.consentMeta}>
          {t.newVersion} {version}
        </p>
        <UpdateOffer
          update={update}
          install={() => void choose({ install: true })}
          later={
            <Button variant="ghost" onClick={() => putOff(version)}>
              {t.later}
            </Button>
          }
        />
      </div>
    </Window>
  );
}
