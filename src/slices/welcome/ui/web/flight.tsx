import { useEffect, useRef } from "react";
import type { CSSProperties } from "react";

type Props = { paused: boolean };
type Draw = (
  c: CanvasRenderingContext2D,
  w: number,
  h: number,
  t: number,
  dt: number,
) => void;

const FILL: CSSProperties = {
  position: "absolute",
  inset: 0,
  width: "100%",
  height: "100%",
  pointerEvents: "none",
  display: "block",
  overflow: "hidden",
};
const TAU = Math.PI * 2;
const DIR = { x: -0.958, y: 0.287 }; // нормализованный вектор (-1, .30)
const rnd = (a: number, b: number): number => a + Math.random() * (b - a);

// Общий цикл: ограничение DPR и шага, пауза, скрытая вкладка, ресайз, очистка.
function useCanvasLoop(paused: boolean, make: () => Draw) {
  const ref = useRef<HTMLCanvasElement>(null);
  const drawRef = useRef<Draw | null>(null);
  const tRef = useRef(0);
  useEffect(() => {
    const cv = ref.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    const draw = drawRef.current ?? (drawRef.current = make());
    let w = 1,
      h = 1,
      raf = 0,
      last = 0;
    const resize = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const r = cv.getBoundingClientRect();
      w = Math.max(1, r.width);
      h = Math.max(1, r.height);
      cv.width = Math.round(w * dpr);
      cv.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      draw(ctx, w, h, tRef.current, 0);
    };
    const frame = (now: number) => {
      raf = 0;
      if (document.hidden) return;
      const dt = last ? Math.min((now - last) / 1000, 0.05) : 0;
      last = now;
      tRef.current += dt;
      draw(ctx, w, h, tRef.current, dt);
      raf = requestAnimationFrame(frame);
    };
    const start = () => {
      if (paused || raf || document.hidden) return;
      last = 0;
      raf = requestAnimationFrame(frame);
    };
    const stop = () => {
      if (raf) cancelAnimationFrame(raf);
      raf = 0;
    };
    const onVis = () => (document.hidden ? stop() : start());
    const ro = new ResizeObserver(resize);
    ro.observe(cv);
    resize();
    document.addEventListener("visibilitychange", onVis);
    start();
    return () => {
      stop();
      ro.disconnect();
      document.removeEventListener("visibilitychange", onVis);
    };
  }, [paused, make]);
  return ref;
}

type Star = { u: number; v: number; s: number; tw: number };
type Streak = {
  x: number;
  y: number;
  len: number;
  life: number;
  max: number;
  sp: number;
};
const BANDS = [
  { n: 110, speed: 30, size: 0.8, alpha: 0.5 },
  { n: 55, speed: 60, size: 1.3, alpha: 0.75 },
  { n: 22, speed: 100, size: 2, alpha: 1 },
] as const;

function makeStarfield(): Draw {
  const bands = BANDS.map((b) => ({
    ...b,
    stars: Array.from(
      { length: b.n },
      (): Star => ({
        u: Math.random(),
        v: Math.random(),
        s: rnd(0.6, 1.3),
        tw: rnd(0, TAU),
      }),
    ),
  }));
  const streaks: Streak[] = [];
  return (c, w, h, t, dt) => {
    c.clearRect(0, 0, w, h);
    const sc = Math.max(0.5, Math.min(1, w / 1200));
    c.lineCap = "round";
    for (const b of bands) {
      const sp = b.speed * sc;
      const du = (DIR.x * sp * dt) / w,
        dv = (DIR.y * sp * dt) / h;
      const trail = b.speed >= 100 ? sp * 0.07 : 0;
      for (const s of b.stars) {
        s.u = (s.u + du + 1) % 1;
        s.v = (s.v + dv + 1) % 1;
        const x = s.u * w,
          y = s.v * h,
          r = b.size * s.s;
        const a = (b.alpha * (0.7 + 0.3 * Math.sin(t * 1.8 + s.tw))).toFixed(3);
        if (trail > 0) {
          c.strokeStyle = `rgba(200,222,255,${a})`;
          c.lineWidth = r * 0.8;
          c.beginPath();
          c.moveTo(x, y);
          c.lineTo(x - DIR.x * trail, y - DIR.y * trail);
          c.stroke();
        }
        c.fillStyle = `rgba(228,238,255,${a})`;
        c.fillRect(x - r / 2, y - r / 2, r, r);
      }
    }
    if (streaks.length < 3 && Math.random() < dt * 0.25) {
      streaks.push({
        x: rnd(w * 0.3, w * 1.1),
        y: rnd(-h * 0.1, h * 0.5),
        len: rnd(160, 380) * sc,
        life: 0,
        max: rnd(5, 9),
        sp: rnd(35, 60) * sc,
      });
    }
    for (let i = streaks.length - 1; i >= 0; i--) {
      const s = streaks[i];
      if (!s) continue;
      s.life += dt;
      s.x += DIR.x * s.sp * dt;
      s.y += DIR.y * s.sp * dt;
      if (s.life > s.max) {
        streaks.splice(i, 1);
        continue;
      }
      const a = Math.sin((Math.PI * s.life) / s.max) * 0.22;
      const tx = s.x - DIR.x * s.len,
        ty = s.y - DIR.y * s.len;
      const g = c.createLinearGradient(s.x, s.y, tx, ty);
      g.addColorStop(0, `rgba(185,212,255,${a})`);
      g.addColorStop(1, "rgba(185,212,255,0)");
      c.strokeStyle = g;
      for (const lw of [10 * sc, 2.2 * sc]) {
        c.globalAlpha = lw > 5 ? 0.3 : 1;
        c.lineWidth = lw;
        c.beginPath();
        c.moveTo(s.x, s.y);
        c.lineTo(tx, ty);
        c.stroke();
      }
      c.globalAlpha = 1;
    }
  };
}

type P = {
  x: number;
  y: number;
  vx: number;
  vy: number;
  life: number;
  max: number;
  warm: boolean;
};
const NOZ = [
  { x: 180 / 1672, y: 628 / 941, ph: 0 },
  { x: 259 / 1672, y: 718 / 941, ph: 1.7 },
] as const;
const TILT = -0.21;
// слои факела: длина, полуширина, яркость, фаза волны давления
const BEAM = [
  [300, 30, 0.16, 0],
  [230, 21, 0.24, 1.3],
  [160, 15, 0.34, 2.6],
] as const;
const SEG = 14;

function makeEngine(): Draw {
  const ps: P[] = [];
  let acc = 0,
    alt = 0;
  return (c, w, h, t, dt) => {
    c.clearRect(0, 0, w, h);
    c.globalCompositeOperation = "lighter";
    c.lineCap = "round";
    const u = w / 1672,
      ang = Math.atan2(DIR.y, DIR.x);
    for (const n of NOZ) {
      const x = n.x * w,
        y = n.y * h;
      // мягкое «дыхание» яркости и длины
      const br =
        0.88 +
        0.07 * Math.sin(t * 1.3 + n.ph) +
        0.04 * Math.sin(t * 2.9 + n.ph * 2);
      const ln = 1 + 0.06 * Math.sin(t * 0.9 + n.ph * 1.5);
      // белое раскалённое ядро: эллиптический радиальный градиент без жёсткого края
      for (const [m, k] of [
        [1, 1],
        [2.6, 0.32],
      ] as const) {
        const rr = 19 * u * br * m;
        c.save();
        c.translate(x, y);
        c.rotate(TILT);
        c.scale(1, 2.4);
        const g = c.createRadialGradient(0, 0, 0, 0, 0, rr);
        g.addColorStop(0, `rgba(255,255,255,${0.95 * k})`);
        g.addColorStop(0.22, `rgba(215,244,255,${0.7 * k})`);
        g.addColorStop(0.5, `rgba(90,200,255,${0.32 * k})`);
        g.addColorStop(0.8, `rgba(25,80,230,${0.12 * k})`);
        g.addColorStop(1, "rgba(10,40,200,0)");
        c.fillStyle = g;
        c.fillRect(-rr, -rr, rr * 2, rr * 2);
        c.restore();
      }
      // плазменный факел: наложение мягких эллипсов вдоль оси с волнами давления
      c.save();
      c.translate(x, y);
      c.rotate(ang);
      for (const [len, rad, a0, ph] of BEAM) {
        const L = len * u * ln,
          step = L / SEG;
        for (let i = 0; i < SEG; i++) {
          const s = i / SEG,
            wx = x + DIR.x * s * L;
          const fade = Math.max(0, Math.min(1, wx / (0.15 * w)));
          if (fade <= 0) continue;
          const wave =
            0.9 + 0.1 * Math.sin(s * TAU * 2.2 - t * 3.2 + ph + n.ph);
          const a = a0 * Math.pow(1 - s, 0.85) * wave * br * fade;
          const r = rad * u * br * (1 - 0.6 * s),
            cr = Math.round(225 - 190 * s),
            cg = Math.round(248 - 110 * s);
          c.save();
          c.translate(s * L, 0);
          c.scale(step * 3.2, r);
          const g = c.createRadialGradient(0, 0, 0, 0, 0, 1);
          g.addColorStop(0, `rgba(${cr},${cg},255,${a})`);
          g.addColorStop(
            0.45,
            `rgba(${Math.round(cr * 0.5)},${Math.round(cg * 0.8)},255,${a * 0.5})`,
          );
          g.addColorStop(1, "rgba(20,60,220,0)");
          c.fillStyle = g;
          c.fillRect(-1, -1, 2, 2);
          c.restore();
        }
      }
      c.restore();
    }
    acc += dt * 25;
    while (acc >= 1 && ps.length < 260) {
      acc -= 1;
      alt ^= 1;
      const n = NOZ[alt] ?? NOZ[0];
      const sp = rnd(260, 420) * u,
        j = rnd(-22, 22) * u;
      ps.push({
        x: n.x * w,
        y: n.y * h,
        vx: DIR.x * sp - DIR.y * j,
        vy: DIR.y * sp + DIR.x * j,
        life: 0,
        max: rnd(0.5, 1),
        warm: false,
      });
    }
    if (Math.random() < dt * 0.6) {
      for (let k = Math.round(rnd(5, 10)); k > 0; k--) {
        ps.push({
          x: (715 / 1672) * w,
          y: (565 / 941) * h,
          vx: rnd(-40, 40) * u,
          vy: rnd(-70, -10) * u,
          life: 0,
          max: rnd(0.3, 0.7),
          warm: true,
        });
      }
    }
    for (let i = ps.length - 1; i >= 0; i--) {
      const p = ps[i];
      if (!p) continue;
      p.life += dt;
      if (p.life > p.max) {
        ps.splice(i, 1);
        continue;
      }
      p.x += p.vx * dt;
      p.y += p.vy * dt;
      if (p.warm) p.vy += 160 * u * dt;
      const ef = Math.min(1, p.x / (0.12 * w));
      if (ef <= 0) {
        ps.splice(i, 1);
        continue;
      }
      const a = (1 - p.life / p.max) * ef,
        tl = p.warm ? 0.03 : 0.017;
      c.strokeStyle = p.warm
        ? `rgba(255,175,85,${a})`
        : `rgba(190,225,255,${a * 0.25})`;
      c.lineWidth = Math.max(0.8, (p.warm ? 1.4 : 1) * u);
      c.beginPath();
      c.moveTo(p.x - p.vx * tl, p.y - p.vy * tl);
      c.lineTo(p.x, p.y);
      c.stroke();
    }
    const cx = (1360 / 1672) * w,
      cy = (292 / 941) * h,
      pw = 70 * u,
      ph = 34 * u;
    c.save();
    c.beginPath();
    c.rect(cx - pw / 2, cy - ph / 2, pw, ph);
    c.clip();
    c.strokeStyle = "rgba(255,190,90,0.75)";
    c.lineWidth = Math.max(1, 1.2 * u);
    c.beginPath();
    for (let i = 0; i < 36; i++) {
      const xx = cx - pw / 2 + (i / 35) * pw;
      const yy =
        cy +
        ph *
          0.32 *
          (Math.sin(i * 0.45 - t * 3) * 0.6 +
            Math.sin(i * 1.3 + t * 1.7) * 0.4);
      if (i === 0) c.moveTo(xx, yy);
      else c.lineTo(xx, yy);
    }
    c.stroke();
    c.fillStyle = "rgba(255,200,110,0.22)";
    c.fillRect(
      cx - pw / 2 + ((t * 0.35) % 1) * pw,
      cy - ph / 2,
      Math.max(1, 1.5 * u),
      ph,
    );
    c.restore();
    const cyc = t % 1.8,
      on = cyc < 0.12 || (cyc > 0.3 && cyc < 0.42);
    const bi = on ? 1 : 0.12,
      bx = (1370 / 1672) * w,
      by = (545 / 941) * h,
      br = 18 * u;
    const bg = c.createRadialGradient(bx, by, 0, bx, by, br);
    bg.addColorStop(0, `rgba(255,110,90,${bi})`);
    bg.addColorStop(0.3, `rgba(255,60,40,${bi * 0.5})`);
    bg.addColorStop(1, "rgba(255,40,30,0)");
    c.fillStyle = bg;
    c.beginPath();
    c.arc(bx, by, br, 0, TAU);
    c.fill();
    c.globalCompositeOperation = "source-over";
  };
}

/** Фон: звёздное поле с параллаксом (декоративно, скрыто от экранных чтецов). */
export function Starfield({ paused }: Props) {
  const ref = useCanvasLoop(paused, makeStarfield);
  return (
    <canvas
      ref={ref}
      aria-hidden="true"
      data-label="Звёздное поле"
      style={FILL}
    />
  );
}

/** Эффекты двигателей поверх иллюстрации корабля (кадр 1672×941). */
export function EngineEffects({ paused }: Props) {
  const ref = useCanvasLoop(paused, makeEngine);
  return (
    <canvas
      ref={ref}
      aria-hidden="true"
      data-label="Эффекты двигателей"
      style={FILL}
    />
  );
}
