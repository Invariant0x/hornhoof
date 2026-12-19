import { useEffect, useState } from "react";
import { api, subscribeStorageWait } from "#api";
import { useCopy, useLocale, type Copy } from "#locale";
import s from "./storage.module.css";

type Storage = {
  quotaBytes: number;
  usedBytes: number;
  availableBytes: number;
  freedBytes: number;
  level: "ok" | "warning" | "critical";
};
type Text = {
  low: string;
  waiting: string;
  usage: (used: string, quota: string) => string;
  cleaning: (freed: string) => string;
  hold: string;
  action: string;
};

const copy: Copy<Text> = {
  en: {
    low: "Storage is running low",
    waiting: "Saving is waiting for free space",
    usage: (u, q) => `${u} of ${q} GiB used`,
    cleaning: (f) => `Temporary data is being cleared automatically. Freed so far: ${f} GiB.`,
    hold: "The app answered 507 (insufficient storage). Your changes are waiting and will be saved automatically. Do not restart the app or close this tab.",
    action: "Free up disk space or increase the limit in Settings → Docker.",
  },
  ru: {
    low: "Заканчивается место в хранилище",
    waiting: "Сохранение ждёт свободного места",
    usage: (u, q) => `Занято ${u} из ${q} ГиБ`,
    cleaning: (f) => `Временные данные очищаются автоматически. Уже освобождено: ${f} ГиБ.`,
    hold: "Приложение ответило 507 (недостаточно места). Изменения ждут и сохранятся автоматически. Не перезапускайте приложение и не закрывайте вкладку.",
    action: "Освободите место на диске или увеличьте лимит в Настройки → Docker.",
  },
  "pt-BR": {
    low: "O armazenamento está acabando",
    waiting: "O salvamento aguarda espaço livre",
    usage: (u, q) => `${u} de ${q} GiB em uso`,
    cleaning: (f) => `Dados temporários estão sendo limpos automaticamente. Liberado até agora: ${f} GiB.`,
    hold: "O app respondeu 507 (armazenamento insuficiente). Suas alterações estão em espera e serão salvas automaticamente. Não reinicie o app nem feche esta aba.",
    action: "Libere espaço em disco ou aumente o limite em Configurações → Docker.",
  },
};

const GiB = 2 ** 30;
const address = "/api/workspace/settings/storage";

export function StorageAlert({ owner }: { owner: boolean }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const [info, setInfo] = useState<Storage | null>(null);
  const [waiting, setWaiting] = useState(false);

  useEffect(() => subscribeStorageWait(setWaiting), []);

  useEffect(() => {
    if (!owner) {
      setInfo(null);
      return;
    }
    const request = new AbortController();
    let timer: number | undefined;
    async function tick() {
      try {
        const value = await api<Storage>(address, { signal: request.signal });
        if (!request.signal.aborted) setInfo(value);
      } catch {
        /* Keep the last known state; try again next cycle. */
      }
      if (!request.signal.aborted) timer = window.setTimeout(tick, 60_000);
    }
    void tick();
    return () => {
      request.abort();
      window.clearTimeout(timer);
    };
  }, [owner]);

  const low = owner && !!info && info.level !== "ok";
  if (!low && !waiting) return null;

  const gib = (bytes: number) =>
    (bytes / GiB).toLocaleString(language, { maximumFractionDigits: 1 });
  const critical = waiting || info?.level === "critical";
  const percent = info && info.quotaBytes > 0 ? Math.min(100, (info.usedBytes / info.quotaBytes) * 100) : 100;

  return (
    <aside
      className={critical ? s.critical : s.plate}
      role={critical ? "alert" : "status"}
      aria-live={critical ? "assertive" : "polite"}
    >
      <strong>{waiting ? t.waiting : t.low}</strong>
      {low && info && (
        <>
          <p>{t.usage(gib(info.usedBytes), gib(info.quotaBytes))}</p>
          <progress className={s.bar} max={100} value={percent} aria-label={t.usage(gib(info.usedBytes), gib(info.quotaBytes))} />
          <p>{t.cleaning(gib(info.freedBytes))}</p>
        </>
      )}
      {waiting && <p>{t.hold}</p>}
      {owner && <p>{t.action}</p>}
    </aside>
  );
}
