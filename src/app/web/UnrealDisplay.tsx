import { useEffect, useRef, useState } from "react";
import { useLocale } from "#locale";
import style from "./unreal.module.css";

const phases = {
  loading: ["Открываем сцену Unreal", "Opening the Unreal scene", "Abrindo a cena Unreal"],
  absent: ["Нет пакета Unreal 5.9 Shipping", "Unreal 5.9 Shipping package missing", "Pacote Unreal 5.9 Shipping ausente"],
  refused: ["Нет доступа к сцене", "Scene access denied", "Acesso à cena negado"],
  isolation: ["Браузеру нужна изоляция страницы", "Page isolation required", "É necessário isolar a página"],
  gpu: ["WebGPU недоступен на устройстве", "WebGPU is unavailable on this device", "WebGPU indisponível neste dispositivo"],
  runtime: ["Unreal запущен. Ждём кадр с Иваном", "Unreal started. Waiting for Ivan", "Unreal iniciado. Aguardando Ivan"],
  scene: ["Карта и Иван готовы", "Map and Ivan ready", "Mapa e Ivan prontos"],
  missing: ["Unreal не подтвердил карту или Ивана", "Unreal could not verify the map or Ivan", "Unreal não confirmou o mapa ou Ivan"],
  error: ["Не удалось загрузить сцену", "Could not open the scene", "Não foi possível abrir a cena"],
  timeout: ["Время ожидания сцены истекло", "Scene timed out", "Tempo de espera esgotado"],
  exit: ["Unreal завершил работу", "Unreal exited", "Unreal encerrado"],
} as const;
type Report = { phase: keyof typeof phases; tier?: string };
type Status = (value: "loading" | "ready" | "error") => void;
const adapter = "/api/rendercore/unreal/view.mjs";

function progress(phase: Report["phase"]) {
  if (phase === "scene") return "ready";
  return phase === "loading" || phase === "runtime" ? "loading" : "error";
}

export function UnrealDisplay({ status }: { status: Status }) {
  const host = useRef<HTMLDivElement>(null);
  const [state, update] = useState<Report>({ phase: "loading" });
  const [revision, reload] = useState(0);
  const { language } = useLocale();
  const index = language === "ru" ? 0 : language === "en" ? 1 : 2;
  useEffect(() => {
    let stop: (() => void) | undefined;
    let active = true;
    const report = (current: Report) => {
      if (!active) return;
      update(current);
      status(progress(current.phase));
    };
    report({ phase: "loading" });
    import(/* @vite-ignore */ adapter).then(({ openUnreal }) => {
      if (!active) return;
      stop = openUnreal({
        element: host.current,
        entry: "/api/rendercore/site/index.html?tier=desktop&sw=0",
        title: "Unreal Engine 5.9 · Ivan",
        report,
      });
    }).catch(() => report({ phase: "absent" }));
    return () => { active = false; stop?.(); };
  }, [revision, status]);

  return (
    <div className={style.screen} data-unreal={state.phase} data-tier={state.tier}>
      <div ref={host} className={style.frame} />
      <div className={style.state} role="status">
        <small>RenderCore · UE 5.9{state.tier && " · " + state.tier}</small>
        <span>{phases[state.phase][index]}</span>
        {progress(state.phase) === "error" && (
          <button type="button" onClick={() => reload(v => v + 1)}>{["Повторить", "Retry", "Tentar novamente"][index]}</button>
        )}
      </div>
    </div>
  );
}
