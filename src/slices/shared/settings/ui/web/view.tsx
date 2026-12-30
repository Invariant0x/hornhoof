import type { Feature } from "@contract";
import { api, useResource } from "#api";
import { BrandMark, Button, CopyButton, Field, LanguageMenu, Notice, Loading, Switch } from "#controls";
import { useCopy, useLocale } from "#locale";
import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  ArrowUpRight,
  Cpu,
  HardDrive,
  Layers,
  MemoryStick,
  Orbit,
  Fingerprint,
  Settings2,
} from "lucide-react";
import { copy } from "./labels";
import { GameMode } from "./gameMode";
import { CheckResult, UpdateSettings, useCheck, type Check } from "./update";
import { autosave, type SaveSettings, type SettingsError } from "./autosave";
import {
  defaults,
  aboutState,
  type AboutState,
  initialLimits,
  installCommand,
  quotaText,
  validInstance,
  type Config,
  type Installation,
} from "./model";
import s from "./settings.module.css";

type Props = Partial<Feature> & {
  externalLink?: ReactNode;
  accountEmail?: ReactNode;
  /** The person's own messenger accounts, from the slices that keep them. */
  messengers?: ReactNode;
  /** What the ship works on, from the slice that keeps it. */
  repository?: ReactNode;
  /** The Docker page is open; the host keeps it in the address. */
  docker?: boolean;
  onDocker?: (docker: boolean) => void;
  about?: boolean;
  /** Whose data and pictures the 3D world shows: their licenses ask for it. */
  credits?: string;
  characterDecisions?: boolean;
  onCharacterDecisions?: (enabled:boolean)=>Promise<boolean>;
  gameMode?: boolean;
  onGameMode?: (enabled:boolean)=>Promise<boolean>;
  hosted?: boolean;
  participant?: boolean;
  value?: Config;
  onSave?: SaveSettings;
};
const repo = "https://github.com/Invariant0x/hornhoof";
const address = "/api/shared/settings";

/** The version page for a given state; «Try again» is offered only when the version could not be had. */
export function AboutSheet({ state, onRetry, check, credits }: { state: AboutState; onRetry: () => void; check?: Check | null; credits?: string }) {
  const t = useCopy(copy);
  return (
    <section className={s.sheet}>
      <div className={s.product}>
        <BrandMark />
        <div>
          <h2>HORNHOOF</h2>
          <p role="status">
            {state.kind === "loading" ? t.loading : state.kind === "version" ? t.version + " · " + state.text : t.versionError}
          </p>
        </div>
        {state.kind === "error" && <Button onClick={onRetry}>{t.retry}</Button>}
        {check && (
          <Button disabled={check.outcome === "asking"} onClick={check.check}>
            {check.outcome === "asking" ? t.checking : t.checkUpdates}
          </Button>
        )}
      </div>
      {check && <CheckResult {...check} />}
      <a href={repo} target="_blank" rel="noopener noreferrer">
        {t.github}
        <ArrowUpRight />
      </a>
      {credits && (
        <a className={s.credits} href={credits} target="_blank" rel="noopener noreferrer">
          {t.credits}
        </a>
      )}
    </section>
  );
}

function useVersion() {
  const { data, error, run } = useResource((signal) => api<{ version: string }>(address + "/version", { signal }));
  return { state: aboutState(error ? null : (data ?? undefined)), onRetry: () => void run(async () => {}) };
}
function About({ credits }: { credits?: string }) {
  return <AboutSheet {...useVersion()} check={useCheck()} credits={credits} />;
}
/** A member may not ask about updates, so nothing is polled for them. */
function MemberAbout({ credits }: { credits?: string }) {
  return <AboutSheet {...useVersion()} credits={credits} />;
}

function Docker() {
  const t = useCopy(copy);
  const { data, error, run } = useResource((signal) => api<Installation>(address, { signal }));
  const version = useVersion().state;
  if (!data) return <Loading text={t.loading} error={!!error && t.loadError} onRetry={() => void run(async () => {})} />;
  return <LimitsEditor data={data} version={version.kind === "version" ? version.text : undefined} />;
}

export function LimitsEditor({ data, version }: { data: Installation; version?: string }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const current = initialLimits(data);
  const [draft, edit] = useState(current);
  const [notice, notify] = useState<{ value: string; ok: boolean }>();
  const command = installCommand(data.instance, draft, version);
  const rows = [
    ["cpu", Cpu, "%", 10, 100],
    ["memory", MemoryStick, "%", 10, 100],
    ["disk", HardDrive, t.gib, 1, 4096],
  ] as const;
  const instance = validInstance(data.instance) ? data.instance : undefined;
  return (
    <>
      <dl className={s.info}>
        {typeof data.machine === "string" && data.machine && (
          <div>
            <dt>{t.machine}</dt>
            <dd>
              <bdi>{data.machine}</bdi>
            </dd>
          </div>
        )}
        <div>
          <dt>{t.instance}</dt>
          <dd>{instance ?? t.unknown}</dd>
        </div>
      </dl>
      <div className={s.resources}>
        <div className={s.head}>
          <span>{t.resource}</span>
          <span>{t.current}</span>
          <span>{t.next}</span>
        </div>
        {rows.map(([field, Icon, unit, min, max]) => {
          const quota = field === "disk" ? quotaText(data.quotaBytes, { gib: t.gib, bytes: t.bytes }, language) : undefined;
          const actual = current[field] ? current[field] + " " + unit : (quota ?? t.unknown);
          const value = draft[field];
          const invalid = !!value && (/\D/.test(value) || Number(value) < min || Number(value) > max);
          return (
            <label className={s.limit} key={field}>
              <span>
                <Icon aria-hidden />
                {t[field]}
              </span>
              <span>{actual}</span>
              <span>
                <input
                  type="number"
                  min={min}
                  max={max}
                  step="1"
                  inputMode="numeric"
                  value={value}
                  aria-label={t.next + " · " + t[field] + ", " + unit}
                  aria-invalid={invalid}
                  onChange={(event) => {
                    edit({ ...draft, [field]: event.currentTarget.value });
                    notify(undefined);
                  }}
                />
                {unit}
              </span>
            </label>
          );
        })}
      </div>
      <p>{t.range}</p>
      {!instance && <Notice error>{t.missing}</Notice>}
      {command && (
        <div className={s.command}>
          <code tabIndex={0}>{command}</code>
          <p>{t.run}</p>
          {notice?.value === command && <Notice error={!notice.ok}>{notice.ok ? t.copied : t.manual}</Notice>}
        </div>
      )}
      <div className={s.buttons}>
        <Button
          onClick={() => {
            edit(current);
            notify(undefined);
          }}
        >
          {t.reset}
        </Button>
        <CopyButton variant="primary" disabled={!command} value={command ?? ""} text={t.copy} done={t.copy}
          onResult={(ok) => notify({ value: command ?? "", ok })} />
      </div>
    </>
  );
}

export default function Settings({
  externalLink,
  hosted = false,
  characterDecisions = false,
  onCharacterDecisions,
  gameMode = true,
  onGameMode,
  participant = false,
  about = false,
  credits,
  value = defaults,
  onSave,
  accountEmail,
  messengers,
  repository,
  docker = false,
  onDocker,
}: Props) {
  const t = useCopy(copy);
  const [draft, edit] = useState(value);
  const [savingChoice, setSavingChoice] = useState(false);
  // Apart from the name's: a choice that was kept says nothing of a name that was not.
  const [choiceRefused, refuseChoice] = useState(false);
  const [error, notify] = useState<SettingsError>();
  const host = useRef({ participant, onSave });
  host.current = { participant, onSave };
  const [saver] = useState(() => autosave(value, () => host.current, notify));
  useEffect(() => {
    if (!saver.receive(value)) return;
    edit(value);
    notify(undefined);
  }, [saver, value]);
  // Switching tabs, opening About in the same window, or closing it may skip input blur.
  useEffect(() => () => { void saver.flush(); }, [saver, about, docker]);
  function change(next: Config) {
    edit(next);
    saver.change(next, next.motion !== draft.motion);
  }
  async function choose(save: () => Promise<boolean>) {
    setSavingChoice(true);
    try { refuseChoice(!await save()); }
    catch { refuseChoice(true); }
    finally { setSavingChoice(false); }
  }
  if (about) return participant ? <MemberAbout credits={credits} /> : <About credits={credits} />;
  const mayRead = hosted && !participant;
  return (
    <section className={s.sheet}>
      {mayRead && (
        <div className={s.tabs}>
          <Button variant="ghost" aria-pressed={!docker} onClick={() => onDocker?.(false)}>
            <Settings2 aria-hidden />
            {t.general}
          </Button>
          <Button variant="ghost" aria-pressed={docker} onClick={() => onDocker?.(true)}>
            <Layers aria-hidden />
            Docker
          </Button>
        </div>
      )}
      {mayRead && docker ? (
        <Docker />
      ) : (
        <>
          <form
            className={s.general}
            onSubmit={(event) => {
              event.preventDefault();
              void saver.flush();
            }}
          >
            <div className={s.line}>
              <span>{t.language}</span>
              <LanguageMenu />
            </div>
            <Field
              label={t.name}
              maxLength={32}
              readOnly={participant}
              hint={participant ? t.ownerNames : undefined}
              value={participant ? value.name : draft.name}
              aria-invalid={error === "invalid"}
              onChange={(event) => change({ ...draft, name: event.currentTarget.value })}
              onBlur={() => void saver.flush()}
            />
            <Switch checked={draft.motion} icon={<Orbit aria-hidden />}
              onClick={() => change({ ...draft, motion: !draft.motion })}>
              {t.motion}
            </Switch>
            {onGameMode && (
              <GameMode on={gameMode} busy={savingChoice} onChange={(on) => choose(() => onGameMode(on))} />
            )}
            {onCharacterDecisions && gameMode && (
              <Switch checked={characterDecisions} icon={<Fingerprint aria-hidden />} disabled={savingChoice}
                onClick={() => void choose(() => onCharacterDecisions(!characterDecisions))}>
                {t.personality}
              </Switch>
            )}
            {(error || choiceRefused) && <Notice error>{t[error ?? "failed"]}</Notice>}
          </form>
          {mayRead && <UpdateSettings />}
          {accountEmail}
          {messengers}
          {repository}
          {externalLink}
        </>
      )}
    </section>
  );
}
