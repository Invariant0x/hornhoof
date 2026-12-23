import { useEffect, useRef } from "react";
import s from "./workChatMedia.module.css";

/** One bar stands for this much sound. */
const STEP_MS = 70;
const BAR = 3;
const PITCH = 5;

/**
 * The microphone's loudness as thin rounded bars that come in at the right and run to the left. It also tells its row
 * how loud it is now (`--level`). Without a stream the last picture stays. The audio context lives as long as the
 * stream is shown.
 */
export function Wave({ stream }: { stream?: MediaStream }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const el = canvas.current;
    const paint = el?.getContext("2d");
    if (!el || !paint || !stream || typeof AudioContext === "undefined") return;
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    analyser.fftSize = 1024;
    context.createMediaStreamSource(stream).connect(analyser);
    void context.resume();
    const sound = new Float32Array(analyser.fftSize);
    // The row is full from the start: silence before the first word.
    const bars: number[] = Array(Math.ceil(el.clientWidth / PITCH) + 1).fill(0);
    let since = performance.now();
    let peak = 0;
    let level = 0;
    let frame = requestAnimationFrame(function draw(now) {
      analyser.getFloatTimeDomainData(sound);
      const power = sound.reduce((sum, v) => sum + v * v, 0) / sound.length;
      // The root of the root mean square: an ordinary voice stands well above silence and a loud one still has room.
      const loud = Math.min(1, Math.sqrt(Math.sqrt(power)) * 1.3);
      peak = Math.max(peak, loud);
      level = Math.max(loud, level * 0.85);
      const room = Math.ceil(el.clientWidth / PITCH) + 1;
      // A page that was hidden draws no frames: it catches up by no more than the row holds.
      if (now - since > room * STEP_MS) since = now - room * STEP_MS;
      for (; now - since >= STEP_MS; since += STEP_MS) {
        bars.push(peak);
        peak = loud;
      }
      bars.splice(0, Math.max(0, bars.length - room));
      const ratio = window.devicePixelRatio || 1;
      const width = Math.round(el.clientWidth * ratio);
      const height = Math.round(el.clientHeight * ratio);
      if (el.width !== width || el.height !== height) Object.assign(el, { width, height });
      paint.setTransform(ratio, 0, 0, ratio, 0, 0);
      paint.clearRect(0, 0, el.clientWidth, el.clientHeight);
      paint.fillStyle = getComputedStyle(el).color;
      const shift = ((now - since) / STEP_MS) * PITCH;
      paint.beginPath();
      for (let i = 0; i < bars.length; i++) {
        const tall = Math.max(BAR, (bars[bars.length - 1 - i] ?? 0) * el.clientHeight);
        const x = el.clientWidth - BAR - i * PITCH - shift;
        paint.roundRect(x, (el.clientHeight - tall) / 2, BAR, tall, BAR / 2);
      }
      paint.fill();
      el.parentElement?.style.setProperty("--level", level.toFixed(2));
      frame = requestAnimationFrame(draw);
    });
    return () => {
      cancelAnimationFrame(frame);
      el.parentElement?.style.setProperty("--level", "0");
      void context.close();
    };
  }, [stream]);
  return <canvas ref={canvas} className={s.wave} aria-hidden />;
}
