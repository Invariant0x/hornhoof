import type { Furnishing } from "@contract";
import { CELL_PITCH, DOOR_CLEARANCE, type DecodedDeck, type SpaceRoom } from "./model";

export type DoorGeometry = {
  cx: number;
  cy: number;
  tx: number;
  ty: number;
  nx: number;
  ny: number;
};

export type GlyphClasses = {
  frame: string;
  solid: string;
  line: string;
  accent: string;
  notch: string;
};

// Marching-squares directed edges (inside = 1 on left in y-down grid).
// Bits: 8=TL, 4=TR, 2=BR, 1=BL. Edges: T=0, R=1, B=2, L=3.
const MS_CASES: Readonly<Record<number, readonly (readonly [number, number])[]>> = {
  1: [[2, 3]],
  2: [[1, 2]],
  3: [[1, 3]],
  4: [[0, 1]],
  5: [
    [0, 1],
    [2, 3],
  ],
  6: [[0, 2]],
  7: [[0, 3]],
  8: [[3, 0]],
  9: [[2, 0]],
  10: [
    [3, 0],
    [1, 2],
  ],
  11: [[1, 0]],
  12: [[3, 1]],
  13: [[2, 1]],
  14: [[3, 2]],
};

const contourCache = new WeakMap<DecodedDeck, string>();

function edgePoint(i: number, j: number, edge: number): [number, number] {
  if (edge === 0) return [2 * i + 1, 2 * j];
  if (edge === 1) return [2 * i + 2, 2 * j + 1];
  if (edge === 2) return [2 * i + 1, 2 * j + 2];
  return [2 * i, 2 * j + 1];
}

function fmt(n: number): string {
  return Number(n.toFixed(3)).toString();
}

export function openDeckPath(room: SpaceRoom, deck: DecodedDeck): string {
  const cached = contourCache.get(deck);
  if (cached !== undefined) return cached;

  const { w, h, open } = deck;
  const at = (i: number, j: number): number => (i >= 0 && j >= 0 && i < w && j < h ? open[j * w + i]! : 0);
  const nextMap = new Map<string, [number, number]>();

  for (let j = -1; j < h; j++) {
    for (let i = -1; i < w; i++) {
      const code = (at(i, j) << 3) | (at(i + 1, j) << 2) | (at(i + 1, j + 1) << 1) | at(i, j + 1);
      const segs = MS_CASES[code];
      if (!segs) continue;
      for (const [e0, e1] of segs) {
        const p0 = edgePoint(i, j, e0);
        const p1 = edgePoint(i, j, e1);
        nextMap.set(`${p0[0]},${p0[1]}`, p1);
      }
    }
  }

  const halfPitch = CELL_PITCH * 0.5;
  const ox = w - 1;
  const oy = h - 1;
  const parts: string[] = [];

  while (nextMap.size > 0) {
    const startKey = nextMap.keys().next().value as string;
    const [sx, sy] = startKey.split(",").map(Number) as [number, number];
    const pts: [number, number][] = [[sx, sy]];
    let curKey = startKey;
    while (true) {
      const nxt = nextMap.get(curKey);
      nextMap.delete(curKey);
      if (!nxt) break;
      const nxtKey = `${nxt[0]},${nxt[1]}`;
      if (nxtKey === startKey) break;
      pts.push(nxt);
      curKey = nxtKey;
    }

    const n = pts.length;
    if (n < 3) continue;
    const simplified: [number, number][] = [];
    for (let k = 0; k < n; k++) {
      const a = pts[(k - 1 + n) % n]!;
      const b = pts[k]!;
      const c = pts[(k + 1) % n]!;
      if ((b[0] - a[0]) * (c[1] - b[1]) !== (b[1] - a[1]) * (c[0] - b[0])) {
        simplified.push(b);
      }
    }
    if (simplified.length < 3) continue;

    for (let k = 0; k < simplified.length; k++) {
      const [px2, py2] = simplified[k]!;
      const x = room.x + (px2 - ox) * halfPitch;
      const y = -room.y + (py2 - oy) * halfPitch;
      parts.push(`${k === 0 ? "M" : "L"}${fmt(x)} ${fmt(y)}`);
    }
    parts.push("Z");
  }

  const path = parts.join("");
  contourCache.set(deck, path);
  return path;
}

export function roomDoors(room: SpaceRoom): DoorGeometry[] {
  const rx0 = room.x - room.w * 0.5;
  const rx1 = room.x + room.w * 0.5;
  const ry0 = room.y - room.d * 0.5;
  const ry1 = room.y + room.d * 0.5;
  const out: DoorGeometry[] = [];

  for (const [px, py] of room.ports) {
    const dx = Math.max(rx0 - px, 0, px - rx1);
    const dy = Math.max(ry0 - py, 0, py - ry1);
    if (Math.hypot(dx, dy) > DOOR_CLEARANCE + 0.05) continue;

    const dW = Math.abs(px - rx0);
    const dE = Math.abs(px - rx1);
    const dS = Math.abs(py - ry0);
    const dN = Math.abs(py - ry1);
    const minX = Math.min(dW, dE);
    const minY = Math.min(dS, dN);

    if (minX <= minY) {
      out.push({ cx: px, cy: -py, tx: 0, ty: 1, nx: dW <= dE ? 1 : -1, ny: 0 });
    } else {
      out.push({ cx: px, cy: -py, tx: 1, ty: 0, nx: 0, ny: dN <= dS ? 1 : -1 });
    }
  }
  return out;
}

function Notch({
  x0,
  y0,
  w,
  h,
  dir,
  className,
}: {
  x0: number;
  y0: number;
  w: number;
  h: number;
  dir: "up" | "down" | "right";
  className: string;
}) {
  const cx = x0 + w * 0.5;
  const cy = y0 + h * 0.5;
  const half = 0.085;
  const tip = 0.085;
  let points: string;
  if (dir === "right") {
    points = `${x0 + w - 0.015},${cy - half} ${x0 + w + tip},${cy} ${x0 + w - 0.015},${cy + half}`;
  } else if (dir === "down") {
    points = `${cx - half},${y0 + h - 0.015} ${cx},${y0 + h + tip} ${cx + half},${y0 + h - 0.015}`;
  } else {
    points = `${cx - half},${y0 + 0.015} ${cx},${y0 - tip} ${cx + half},${y0 + 0.015}`;
  }
  return <polygon points={points} className={className} />;
}

function Cup({
  x,
  y,
  hx,
  hy,
  className,
}: {
  x: number;
  y: number;
  hx: number;
  hy: number;
  className: string;
}) {
  const r = 0.062;
  return (
    <g className={className}>
      <circle cx={x} cy={y} r={r} />
      <line x1={x + hx * r} y1={y + hy * r} x2={x + hx * (r + 0.045)} y2={y + hy * (r + 0.045)} />
    </g>
  );
}

function Chair({
  cx,
  cy,
  angle,
  size,
  classes,
}: {
  cx: number;
  cy: number;
  angle: number;
  size: number;
  classes: GlyphClasses;
}) {
  const sw = size;
  const sh = size * 0.72;
  const backH = size * 0.24;
  return (
    <g transform={`translate(${cx} ${cy}) rotate(${angle})`}>
      <rect x={-sw * 0.5} y={-sh * 0.5} width={sw} height={sh} rx={size * 0.16} className={classes.solid} />
      <rect
        x={-sw * 0.52}
        y={-sh * 0.5 - backH * 0.55}
        width={sw * 1.04}
        height={backH}
        rx={backH * 0.45}
        className={classes.accent}
      />
    </g>
  );
}

export function EquipmentGlyph({ item, classes }: { item: Furnishing; classes: GlyphClasses }) {
  const x0 = item.bounds[0] - item.pivot[0];
  const y0 = -(item.bounds[3] - item.pivot[1]);
  const w = item.bounds[2] - item.bounds[0];
  const h = item.bounds[3] - item.bounds[1];
  const cx = x0 + w * 0.5;
  const cy = y0 + h * 0.5;

  if (item.key === "pilot-seat") {
    return (
      <>
        <rect x={x0} y={y0} width={w} height={h} rx={0.08} className={classes.frame} />
        <rect x={x0 + w * 0.26} y={y0 + h * 0.2} width={w * 0.58} height={h * 0.6} rx={0.1} className={classes.solid} />
        <rect x={x0 + w * 0.1} y={y0 + h * 0.14} width={w * 0.22} height={h * 0.72} rx={0.09} className={classes.accent} />
        <rect x={x0 + w * 0.14} y={cy - h * 0.17} width={w * 0.1} height={h * 0.34} rx={0.04} className={classes.line} />
        <rect x={x0 + w * 0.22} y={y0 + h * 0.08} width={w * 0.56} height={h * 0.11} rx={0.04} className={classes.solid} />
        <rect x={x0 + w * 0.22} y={y0 + h * 0.81} width={w * 0.56} height={h * 0.11} rx={0.04} className={classes.solid} />
        <Notch x0={x0} y0={y0} w={w} h={h} dir="right" className={classes.notch} />
      </>
    );
  }

  if (item.key === "pilot-table") {
    const tw = w * 0.5;
    const th = h * 0.52;
    const chairSize = Math.min(w, h) * 0.24;
    return (
      <>
        <rect x={x0} y={y0} width={w} height={h} rx={0.08} className={classes.frame} />
        <Chair cx={x0 + w * 0.14} cy={cy} angle={-90} size={chairSize} classes={classes} />
        <Chair cx={x0 + w * 0.86} cy={cy} angle={90} size={chairSize} classes={classes} />
        <rect x={cx - tw * 0.5} y={cy - th * 0.5} width={tw} height={th} rx={0.14} className={classes.solid} />
        <rect
          x={cx - tw * 0.4}
          y={cy - th * 0.38}
          width={tw * 0.8}
          height={th * 0.76}
          rx={0.08}
          className={classes.line}
        />
        <Cup x={cx - tw * 0.22} y={cy - th * 0.12} hx={-1} hy={0} className={classes.line} />
        <Cup x={cx + tw * 0.22} y={cy + th * 0.12} hx={1} hy={0} className={classes.line} />
        <Notch x0={x0} y0={y0} w={w} h={h} dir="up" className={classes.notch} />
      </>
    );
  }

  if (item.key === "berth-table") {
    const tw = w * 0.52;
    const th = h * 0.48;
    const chairSize = Math.min(w, h) * 0.2;
    return (
      <>
        <rect x={x0} y={y0} width={w} height={h} rx={0.09} className={classes.frame} />
        <Chair cx={cx} cy={y0 + h * 0.14} angle={0} size={chairSize} classes={classes} />
        <Chair cx={cx} cy={y0 + h * 0.86} angle={180} size={chairSize} classes={classes} />
        <Chair cx={x0 + w * 0.14} cy={cy} angle={-90} size={chairSize} classes={classes} />
        <Chair cx={x0 + w * 0.86} cy={cy} angle={90} size={chairSize} classes={classes} />
        <rect x={cx - tw * 0.5} y={cy - th * 0.5} width={tw} height={th} rx={0.14} className={classes.solid} />
        <rect
          x={cx - tw * 0.42}
          y={cy - th * 0.38}
          width={tw * 0.84}
          height={th * 0.76}
          rx={0.07}
          className={classes.line}
        />
        <Cup x={cx} y={cy - th * 0.27} hx={0} hy={-1} className={classes.line} />
        <Cup x={cx} y={cy + th * 0.27} hx={0} hy={1} className={classes.line} />
        <Cup x={cx - tw * 0.31} y={cy} hx={-1} hy={0} className={classes.line} />
        <Cup x={cx + tw * 0.31} y={cy} hx={1} hy={0} className={classes.line} />
        <Notch x0={x0} y0={y0} w={w} h={h} dir="up" className={classes.notch} />
      </>
    );
  }

  if (item.key.startsWith("terminal-") || item.key.startsWith("desk-")) {
    const isTerminal = item.key.startsWith("terminal-");
    const consoleAtBottom = Math.abs(item.bounds[1] - item.pivot[1]) < Math.abs(item.bounds[3] - item.pivot[1]);
    const dw = w - 0.16;
    const dh = h * 0.44;
    const deskX = x0 + 0.08;
    const deskY = y0 + 0.07;
    const stoolR = Math.min(w * 0.15, h * 0.17);
    const stoolY = y0 + h * 0.75;
    const backR = stoolR + 0.075;

    return (
      <>
        <rect x={x0} y={y0} width={w} height={h} rx={0.07} className={classes.frame} />
        <g transform={consoleAtBottom ? `translate(0 ${2 * cy}) scale(1 -1)` : undefined}>
          <rect x={deskX} y={deskY} width={dw} height={dh} rx={0.06} className={classes.solid} />
          {isTerminal ? (
            <>
              <line
                x1={deskX + dw * 0.14}
                y1={deskY + dh * 0.28}
                x2={deskX + dw * 0.36}
                y2={deskY + dh * 0.22}
                className={classes.accent}
              />
              <line
                x1={deskX + dw * 0.4}
                y1={deskY + dh * 0.22}
                x2={deskX + dw * 0.6}
                y2={deskY + dh * 0.22}
                className={classes.accent}
              />
              <line
                x1={deskX + dw * 0.64}
                y1={deskY + dh * 0.22}
                x2={deskX + dw * 0.86}
                y2={deskY + dh * 0.28}
                className={classes.accent}
              />
              <rect
                x={cx - dw * 0.26}
                y={deskY + dh * 0.56}
                width={dw * 0.52}
                height={dh * 0.22}
                rx={0.03}
                className={classes.line}
              />
            </>
          ) : (
            <>
              <rect
                x={cx - dw * 0.22}
                y={deskY + dh * 0.18}
                width={dw * 0.44}
                height={dh * 0.16}
                rx={0.03}
                className={classes.accent}
              />
              <rect
                x={cx - dw * 0.18}
                y={deskY + dh * 0.54}
                width={dw * 0.36}
                height={dh * 0.22}
                rx={0.03}
                className={classes.line}
              />
              <rect
                x={deskX + dw * 0.78}
                y={deskY + dh * 0.34}
                width={dw * 0.14}
                height={dh * 0.42}
                rx={0.025}
                className={classes.line}
              />
            </>
          )}
          <circle cx={cx} cy={stoolY} r={stoolR} className={classes.solid} />
          <path
            d={`M ${fmt(cx - backR * 0.72)} ${fmt(stoolY + backR * 0.68)} A ${fmt(backR)} ${fmt(backR)} 0 0 0 ${fmt(cx + backR * 0.72)} ${fmt(stoolY + backR * 0.68)}`}
            className={classes.accent}
            fill="none"
          />
        </g>
        <Notch x0={x0} y0={y0} w={w} h={h} dir={consoleAtBottom ? "down" : "up"} className={classes.notch} />
      </>
    );
  }

  // Fallback stylized equipment crate/box
  const pad = Math.min(w, h) * 0.12;
  const inner = Math.min(w, h) * 0.24;
  return (
    <>
      <rect x={x0} y={y0} width={w} height={h} rx={0.07} className={classes.frame} />
      <rect x={x0 + pad} y={y0 + pad} width={w - pad * 2} height={h - pad * 2} rx={0.04} className={classes.solid} />
      <rect
        x={x0 + inner}
        y={y0 + inner}
        width={w - inner * 2}
        height={h - inner * 2}
        rx={0.025}
        className={classes.line}
      />
      <line x1={x0 + pad} y1={y0 + pad} x2={x0 + inner} y2={y0 + inner} className={classes.line} />
      <line x1={x0 + w - pad} y1={y0 + pad} x2={x0 + w - inner} y2={y0 + inner} className={classes.line} />
      <line x1={x0 + pad} y1={y0 + h - pad} x2={x0 + inner} y2={y0 + h - inner} className={classes.line} />
      <line x1={x0 + w - pad} y1={y0 + h - pad} x2={x0 + w - inner} y2={y0 + h - inner} className={classes.line} />
      <Notch x0={x0} y0={y0} w={w} h={h} dir="up" className={classes.notch} />
    </>
  );
}
