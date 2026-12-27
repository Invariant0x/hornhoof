import { api, keepSame, pollVisible } from "#api";
import { Button, Notice, Window, dialogStyles, Switch } from "#controls";
import { useCopy } from "#locale";
import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { copy } from "./labels";
import s from "./settings.module.css";

/** F96: what the installation knows of new versions. */
export type Update = {
  current: string;
  available: string | null;
  fullInstall: boolean;
  auto: boolean;
  installing: boolean;
  /** How much of it is downloaded; at 100 it is unpacked. */
  percent?: number;
  waiting: boolean;
  error: string | null;
};
type Choice = { auto?: boolean; install?: boolean; check?: boolean };
const address = "/api/shared/settings/update";

/** Asked again every half minute while the page is seen: a restart into another version shows here, and the page loads that version's own. */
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
      set(keepSame<Update | null>(next));
    } catch {
      // The server is away for a restart, or this person may not ask: what was known stays.
    }
  }, []);
  // While a version comes in, how far it is changes by the second.
  const every = update?.installing ? 3_000 : 30_000;
  useEffect(() => pollVisible(every, ask), [every, ask]);
  const choose = async (choice: Choice) => {
    let taken = true;
    try {
      await api(address, { method: "POST", body: JSON.stringify(choice) });
      refuse(undefined);
    } catch {
      taken = false;
      refuse(choice);
    }
    await ask();
    return taken;
  };
  // A refused install reads as any install that failed, so both places say it through the offer. One whose
  // answer was lost but which began is not refused.
  const shown = update && refused?.install && !update.installing && !update.waiting ? { ...update, error: "install_refused" } : update;
  return { update: shown, autoRefused: refused?.auto !== undefined, choose };
}

/** "Check for updates": nothing for whoever may not read the state, else the state and what the last press got. */
export function useCheck(): { update: Update; outcome?: "asking" | "asked" | "failed"; check: () => void; install: () => void } | null {
  const { update, choose } = useUpdate();
  const [outcome, set] = useState<"asking" | "asked" | "failed">();
  const check = async () => {
    set("asking");
    set((await choose({ check: true })) ? "asked" : "failed");
  };
  return update && { update, outcome, check: () => void check(), install: () => void choose({ install: true }) };
}
export type Check = NonNullable<ReturnType<typeof useCheck>>;

function NewVersion({ version, ...shown }: { version: string; role?: string; className?: string }) {
  const t = useCopy(copy);
  return (
    <p {...shown}>
      {t.newVersion} {version}
    </p>
  );
}

export function CheckResult({ update, outcome, install }: Check) {
  const t = useCopy(copy);
  if (outcome === "failed") return <Notice error>{t.checkFailed}</Notice>;
  if (outcome !== "asked") return null;
  if (!update.available) return <p role="status">{t.latest}</p>;
  return (
    <>
      <NewVersion version={update.available} role="status" />
      <UpdateOffer update={update} install={install} />
    </>
  );
}

/** What can be done about an offered version. `later` stands beside the button while there is one to press. */
export function UpdateOffer({ update, install, later }: { update: Update; install: () => void; later?: ReactNode }) {
  const t = useCopy(copy);
  if (!update.available) return null;
  const downloading = update.percent ? `${t.updating} ${update.percent}%` : t.updating;
  const busy = update.installing
    ? update.percent === 100 ? t.unpacking : downloading
    : update.waiting ? t.updateWaiting : undefined;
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
      <Switch checked={update.auto} icon={<RefreshCw aria-hidden />}
        onClick={() => void choose({ auto: !update.auto })}>
        {t.autoUpdate}
      </Switch>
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
        <NewVersion version={version} className={dialogStyles.consentMeta} />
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
