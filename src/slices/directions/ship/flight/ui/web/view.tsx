import { useEffect, useRef, useState } from "react";
import type { FlightProps } from "@contract";
import { mount } from "./scene";
import s from "./flight.module.css";

export default function View({
  entered = false,
  paused = false,
  talk = false,
  onTalk,
  onFallback,
}: FlightProps) {
  const ref = useRef<HTMLDivElement>(null);
  const anchor = useRef<HTMLButtonElement>(null);
  const [exterior, setExterior] = useState(false);
  const settings = useRef({
    entered,
    paused,
    talk,
    exterior,
    zoom: 1,
    angle: 0,
  });
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    Object.assign(settings.current, { entered, paused, talk, exterior });
  }, [entered, paused, talk, exterior]);
  useEffect(() => {
    if (!ref.current || !anchor.current) return;
    const el = ref.current;
    const failedAssets = () => {
      setFailed(true);
      onFallback?.();
    };
    el.addEventListener("failed", failedAssets);
    const handle = requestAnimationFrame(() => {
      try {
        cleanup = mount(el, settings.current, anchor.current!);
      } catch (error) {
        console.error(error);
        setFailed(true);
        onFallback?.();
      }
    });
    let cleanup: (() => void) | undefined;
    return () => {
      el.removeEventListener("failed", failedAssets);
      cancelAnimationFrame(handle);
      cleanup?.();
    };
  }, [onFallback]);
  if (failed) return null;
  return (
    <div
      ref={ref}
      className={entered ? `${s["flight-canvas"]} ${s["flight-open"]}` : s["flight-canvas"]}
      aria-label="Keel: a 3D model of the ship"
    >
      <button
        ref={anchor}
        type="button"
        className={s["flight-officer"]}
        aria-label="Talk to Mira"
        onClick={onTalk}
        style={{ visibility: "hidden" }}
      >
        <span aria-hidden="true" /> Mira
      </button>
      {entered && (
        <div className={s["flight-tools"]}>
          <button
            className={s["flight-toggle"]}
            type="button"
            onClick={() => setExterior((v) => !v)}
          >
            {exterior ? "Cabin" : "Hull"}
          </button>
          <button
            type="button"
            aria-label="Zoom out"
            onClick={() =>
              (settings.current.zoom = Math.max(
                0.76,
                settings.current.zoom - 0.15,
              ))
            }
          >
            −
          </button>
          <button
            type="button"
            aria-label="Reset the camera"
            onClick={() =>
              Object.assign(settings.current, { angle: 0, zoom: 1 })
            }
          >
            ◎
          </button>
          <button
            type="button"
            aria-label="Zoom in"
            onClick={() =>
              (settings.current.zoom = Math.min(
                1.65,
                settings.current.zoom + 0.15,
              ))
            }
          >
            +
          </button>
        </div>
      )}
    </div>
  );
}
