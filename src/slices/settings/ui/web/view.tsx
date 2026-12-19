import { api } from "#api";
import { BrandMark, Button, Field, LanguageMenu, Notice } from "#controls";
import { useCopy, useLocale } from "#locale";
import { useEffect, useState } from "react";
import type { Feature } from "@contract";
import {
  ArrowUpRight,
  Check,
  Copy,
  Cpu,
  HardDrive,
  Layers,
  MemoryStick,
  Orbit,
  Settings2,
} from "lucide-react";
import { copy } from "./labels";
import {
  normalise,
  defaults,
  saveResult,
  GiB,
  initialLimits,
  installCommand,
  validInstance,
  type Config,
  type Installation,
} from "./model";
import s from "./settings.module.css";
export { defaults, normalise, type Config };

type Props = Partial<Feature> & {
  about?: boolean;
  hosted?: boolean;
  participant?: boolean;
  value?: Config;
  onSave?: (settings: Config) => boolean | Promise<boolean>;
  onInfo?: () => void;
  onIntro?: () => void;
};
const repo = "https://github.com/Invariant0x/hornhoof";
const address = "/api/workspace/settings";

function useDetails<T>(path: string) {
  const [result, setResult] = useState<T | null>();
  const [attempt, refresh] = useState(0);
  useEffect(() => {
    const request = new AbortController();
    api<T>(path, { signal: request.signal })
      .then((value) => {
        if (!request.signal.aborted) setResult(value);
      })
      .catch(() => {
        if (!request.signal.aborted) setResult(null);
      });
    return () => request.abort();
  }, [path, attempt]);
  return {
    result,
    retry: () => {
      setResult(undefined);
      refresh((n) => n + 1);
    },
  };
}

function About() {
  const t = useCopy(copy);
  const { result, retry } = useDetails<{ version: string }>(address + "/version");
  return (
    <section className={s.sheet}>
      <div className={s.product}>
        <BrandMark />
        <div>
          <h2>HORNHOOF</h2>
          <p role="status">
            {result === undefined
              ? t.loading
              : result?.version
                ? t.version + " · " + result.version
                : t.versionError}
          </p>
        </div>
        {result !== undefined && !result?.version && <Button onClick={retry}>{t.retry}</Button>}
      </div>
      <a href={repo} target="_blank" rel="noopener noreferrer">
        {t.github}
        <ArrowUpRight />
      </a>
    </section>
  );
}

function Docker() {
  const t = useCopy(copy);
  const { result, retry } = useDetails<Installation>(address);
  if (result === undefined) return <p role="status">{t.loading}</p>;
  if (!result)
    return (
      <div className={s.line}>
        <Notice error>{t.loadError}</Notice>
        <Button onClick={retry}>{t.retry}</Button>
      </div>
    );
  return <LimitsEditor data={result} />;
}

export function LimitsEditor({ data }: { data: Installation }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const current = initialLimits(data);
  const [draft, edit] = useState(current);
  const [notice, notify] = useState<{ value: string; ok: boolean }>();
  const command = installCommand(data.instance, draft);
  async function copyCommand() {
    if (!command) return;
    try {
      await navigator.clipboard.writeText(command);
      notify({ value: command, ok: true });
    } catch {
      notify({ value: command, ok: false });
    }
  }
  const rows = [
    ["cpu", Cpu, "%", 10, 100],
    ["memory", MemoryStick, "%", 10, 100],
    ["disk", HardDrive, t.gib, 1, 4096],
  ] as const;
  const instance = validInstance(data.instance) ? data.instance : undefined;
  return (
    <>
      <dl className={s.info}>
        {data.machine && (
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
          const bytes = field === "disk" && typeof data.quotaBytes === "number" && data.quotaBytes > 0;
          const actual = current[field]
            ? current[field] + " " + unit
            : bytes && data.quotaBytes
              ? data.quotaBytes % GiB === 0
                ? data.quotaBytes / GiB + " " + t.gib
                : data.quotaBytes.toLocaleString(language) + " " + t.bytes
              : t.unknown;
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
        <Button variant="primary" disabled={!command} onClick={copyCommand}>
          <Copy aria-hidden />
          {t.copy}
        </Button>
      </div>
    </>
  );
}

export default function Settings({
  hosted = false,
  participant = false,
  about = false,
  value = defaults,
  onSave,
  onInfo,
  onIntro,
}: Props) {
  const t = useCopy(copy);
  const [draft, edit] = useState(value);
  const [docker, showDocker] = useState(false);
  const [status, notify] = useState<"invalid" | "saving" | "saved" | "failed">();
  if (about) return <About />;
  const mayRead = hosted && !participant;
  return (
    <section className={s.sheet}>
      {mayRead && (
        <div className={s.tabs}>
          <Button variant="ghost" aria-pressed={!docker} onClick={() => showDocker(false)}>
            <Settings2 aria-hidden />
            {t.general}
          </Button>
          <Button variant="ghost" aria-pressed={docker} onClick={() => showDocker(true)}>
            <Layers aria-hidden />
            Docker
          </Button>
        </div>
      )}
      {mayRead && docker ? (
        <Docker />
      ) : (
        <form
          className={s.general}
          onSubmit={async (event) => {
            event.preventDefault();
            const next = normalise(draft);
            if (!next) {
              notify("invalid");
              return;
            }
            if (!onSave || status === "saving") return;
            notify("saving");
            const result = await saveResult(onSave, next);
            if (result === "saved") edit(next);
            notify(result);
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
            value={draft.name}
            aria-invalid={status === "invalid"}
            onChange={(event) => {
              edit({ ...draft, name: event.currentTarget.value });
              notify(undefined);
            }}
          />
          <Button
            variant="ghost"
            className={s.switch}
            role="switch"
            aria-checked={draft.motion}
            onClick={() => {
              edit({ ...draft, motion: !draft.motion });
              notify(undefined);
            }}
          >
            <Orbit aria-hidden />
            {t.motion}
            <i aria-hidden />
          </Button>
          <div className={s.links}>
            {onIntro && !participant && (
              <Button variant="ghost" onClick={onIntro}>
                {t.intro}
                <ArrowUpRight aria-hidden />
              </Button>
            )}
            {onInfo && (
              <Button variant="ghost" onClick={onInfo}>
                {t.about}
                <ArrowUpRight aria-hidden />
              </Button>
            )}
          </div>
          {status && <Notice error={status === "invalid" || status === "failed"}>{t[status]}</Notice>}
          {onSave && (
            <div className={s.buttons}>
              <Button
                onClick={() => {
                  edit({ name: value.name, motion: true });
                  notify(undefined);
                }}
              >
                {t.reset}
              </Button>
              <Button variant="primary" type="submit" disabled={status === "saving"}>
                <Check aria-hidden />
                {t.save}
              </Button>
            </div>
          )}
        </form>
      )}
    </section>
  );
}
