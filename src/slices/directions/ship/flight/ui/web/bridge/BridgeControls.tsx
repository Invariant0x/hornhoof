import { useEffect, useRef, useState } from "react";
import { Mark } from "./Console";
import { tr } from "./labels";
import { lens } from "./camera";
import type { CameraPreset } from "./orbit";
import styles from "./Bridge.module.css";

type Props = {
  yardOpen: boolean;
  busy: boolean;
  selecting: boolean;
  openYard: () => void;
  openMap?: () => void;
  mapOpen?: boolean;
  zoom: number;
  preset: CameraPreset | null;
  pinRoof: boolean;
  select: (preset?: CameraPreset) => void;
  changeZoom: (step: number) => void;
  toggleRoof: () => void;
};

export function BridgeControls({
  yardOpen, busy, selecting, openYard, openMap, mapOpen, preset, zoom, select, changeZoom, pinRoof, toggleRoof,
}: Props) {
  const [cameraMenu, showCamera] = useState(false);
  const camTools = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!cameraMenu) return;
    const dismiss = (e: Event) => {
      const target = e.target as Node;
      if (!camTools.current?.contains(target)) showCamera(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      showCamera(false);
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
      document.removeEventListener("keydown", escape);
    };
  }, [cameraMenu]);
  return (
    <div
      ref={camTools}
      className={styles.controls}
      role="group"
      aria-label={tr("Пульт мостика")}
      data-open={cameraMenu}
    >
      <div className={styles.shipTools}>
        <button
          type="button"
          aria-label={tr("Верфь")}
          aria-pressed={yardOpen}
          data-busy={busy}
          onClick={() => {
            showCamera(false);
            openYard();
          }}
        >
          <Mark name="yard" />
        </button>
        {openMap && (
          <button
            type="button"
            aria-label={tr("Карта команды")}
            aria-expanded={!!mapOpen}
            aria-pressed={!!mapOpen}
            onClick={() => {
              showCamera(false);
              openMap();
            }}
          >
            <Mark name="reporting" />
          </button>
        )}
      </div>
      <button
        type="button"
        className={styles.cameraMenu}
        aria-label={tr("Камера")}
        aria-expanded={cameraMenu}
        onClick={() => showCamera(!cameraMenu)}
      >
        <Mark name="camera" />
      </button>
      <div className={styles.optics}>
        <button
          aria-label={tr("Изометрия")}
          aria-pressed={preset === "iso"}
          type="button"
          onClick={() => select("iso")}
        >
          <Mark name="iso" />
        </button>
        <button
          aria-label={tr("Вид сзади")}
          aria-pressed={preset === "rear"}
          type="button"
          onClick={() => select("rear")}
        >
          <Mark name="rear" />
        </button>
        <button
          aria-label={tr("Держать крышу открытой")}
          aria-pressed={pinRoof}
          data-tip={pinRoof ? tr("Закрыть крышу") : tr("Открыть крышу")}
          disabled={selecting}
          onClick={toggleRoof}
        >
          <Mark name="roof" />
        </button>
      </div>
      <div className={styles.zoom}>
        <button aria-label={tr("Отдалить")} disabled={Math.round(zoom * 100) <= lens.minimum * 100} onClick={() => changeZoom(-0.1)}>
          <Mark name="out" />
        </button>
        <button
          aria-label={tr("Отцентровать и вернуть масштаб 100%")}
          type="button"
          onClick={() => select("iso")}
        >
          <Mark name="centre" />
          {Math.round(zoom * 100)}%
        </button>
        <button
          aria-label={tr("Приблизить")}
          disabled={zoom >= lens.maximum}
          onClick={() => changeZoom(0.1)}
        >
          <Mark name="in" />
        </button>
      </div>
    </div>
  );
}
