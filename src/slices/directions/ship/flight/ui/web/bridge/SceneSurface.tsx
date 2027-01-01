import { Orbit } from "lucide-react";
import type { ComponentType, Ref } from "react";
import { tr } from "./labels";
import styles from "./Bridge.module.css";

type State = "loading" | "ready" | "error";
export type Display = ComponentType<{ status: (state: State) => void }>;
type Props = {
  canvas: Ref<HTMLDivElement>;
  display?: Display;
  covered?: boolean;
  foreground: boolean;
  status: State;
  report: (state: State) => void;
  retry: () => void;
  fitted: boolean;
  name: string;
};

/** A host display owns its loading and retry state. The regular view keeps its empty mount point. */
export function SceneSurface({ canvas, display: View, covered, foreground, status, report, retry, fitted, name }: Props) {
  if (View) {
    return <div className={styles.scenery}>{!covered && !foreground && <View status={report} />}</div>;
  }
  return (
    <>
      <div ref={canvas} className={styles.scenery} />
      <div className={styles.vignette} />
      {status !== "ready" && (
        <div className={styles.loading} role="status">
          {status === "loading" ? (
            <>
              <Orbit size={26} />
              {tr("Загружаем «{ship}»").replace("{ship}", () => name)}
            </>
          ) : (
            <>
              <span>{fitted ? tr("Не удалось загрузить корабль") : tr("Для трёхмерного обзора нужен WebGL 2.")}</span>
              <button onClick={retry}>{tr("Повторить")}</button>
            </>
          )}
        </div>
      )}
    </>
  );
}
