import { useId, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import type { Subgoal, WorkItem } from "@contract";
import { CutFrame } from "#controls";
import { useCopy } from "#locale";
import { Portrait } from "../../../crew/ui/web";
import { pastOf, progressOf, type Row } from "./model";
import { State } from "./TaskParts";
import { copy } from "./copy";
import g from "./graph.module.css";

/** The goal, a sub-goal or a task. */
type Item = { id: string; title: string; kids: Item[]; row?: Row; done?: number; total?: number };
type Node = Item & { depth: number; y: number; from?: Node; follows: boolean };
type Edge = { key: string; d: string; lit?: boolean; busy?: boolean; head?: [number, number] };

/** For each task of a branch, the one it stands right of: the furthest of those it follows.
 *  Only an earlier one counts, so links cannot go round. */
function befores(among: readonly Item[]) {
  const column = new Map<string, number>(), before = new Map<string, string>();
  for (const { id, row } of among) {
    const last = row?.item.after?.filter((x) => column.has(x)).sort((a, b) => column.get(a)! - column.get(b)!).at(-1);
    if (last) before.set(id, last);
    column.set(id, last ? column.get(last)! + 1 : 0);
  }
  return before;
}

/** Between two rows, between two columns, and from a node's top to where its lines meet it. */
const GAP = 10, PORT = 24, LEAST = 48;

/** Left to right; a parent stands level with its first child, so nothing above a pressed node moves.
 *  A row is as tall as its tallest node, so the gap between two rows is free all the way across. */
function layout(root: Item, open: ReadonlySet<string>, tall: (id: string) => number) {
  const nodes: Node[] = [];
  let y = 0;
  function place(item: Item, among: readonly Item[], before: Map<string, string>, depth: number, from?: Node, follows = false) {
    const node: Node = { ...item, depth, y, from, follows };
    nodes.push(node);
    const inner = befores(item.kids);
    const next = among.filter((x) => before.get(x.id) === item.id);
    const kids = !from || open.has(item.id) ? item.kids.filter((x) => !inner.has(x.id)) : [];
    for (const x of next) place(x, among, before, depth + 1, node, true);
    for (const x of kids) place(x, item.kids, inner, depth + 1, node);
    // The goal has a column to itself, so its height pushes no row down.
    if (!next.length && !kids.length) y += Math.max(...nodes.filter((n) => n.y === y && n.from).map((n) => tall(n.id)), LEAST) + GAP;
  }
  place(root, [], new Map(), 0);
  return { nodes, height: Math.max(y, tall(root.id)) };
}

/** Something is being done in it or under it. */
const busy = (item: Item): boolean => item.row?.item.status === "active" || item.kids.some(busy);

/** The goal as a graph: its sub-goals, and a press opens their tasks to the right. What is open is not stored. */
export default function Graph({ goal, subgoals, rows, past = {}, open: show, toGoals }: {
  goal?: string; subgoals: readonly Subgoal[]; rows: Row[]; past?: Readonly<Record<string, number>>; open: (item: WorkItem) => void; toGoals: () => void;
}) {
  const t = useCopy(copy);
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set(subgoals.length === 1 ? [subgoals[0]!.id] : []));
  const task = (row: Row): Item => ({ id: row.item.id, title: row.item.title, row, kids: [] });
  const count = (of: Row[], gone = 0) => progressOf(of.map((r) => r.item), gone);
  const root: Item = {
    id: "goal",
    title: goal || t.noGoal,
    ...count(rows, pastOf(past)),
    kids: [
      ...subgoals.map((x) => {
        const of = rows.filter((r) => r.item.goalId === x.id);
        return { id: x.id, title: x.title, kids: of.map(task), ...count(of, past[x.id]) };
      }),
      ...rows.filter((r) => !subgoals.some((x) => x.id === r.item.goalId)).map(task),
    ],
  };
  const narrow = globalThis.matchMedia?.("(max-width: 620px)").matches;
  const width = narrow ? 160 : 244, side = narrow ? 18 : 37;
  // A title is never cut: a node takes the height its words need, and the layout reads it back, with where
  // the title ends: the lines to a branch begin there.
  const world = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Record<string, { tall: number; end: number }>>({});
  useLayoutEffect(() => {
    const read = () => {
      if (!world.current) return;
      const next = Object.fromEntries([...world.current.querySelectorAll<HTMLElement>("[data-id]")].map((e) => {
        const title = e.querySelector("strong")!;
        return [e.dataset.id!, { tall: e.offsetHeight, end: title.offsetLeft + title.offsetWidth }];
      }));
      setSize((old) => (Object.entries(next).every(([id, s]) => old[id]?.tall === s.tall && old[id].end === s.end) ? old : next));
    };
    read();
    void document.fonts?.ready.then(read);
  });
  const { nodes, height } = layout(root, open, (id) => size[id]?.tall || LEAST);
  const x = (n: Node) => n.depth * (width + side);
  // The goal's lines meet the middle of its ring.
  const port = (n: Node) => n.y + (n.from ? PORT : 32);
  // A line leaves a task at its edge, and the goal or a sub-goal right after its title, fading in up to the edge.
  const leave = (n: Node) => x(n) + (n.row ? width : Math.min((size[n.id]?.end ?? width) + GAP, width));
  const titled = new Set(nodes.flatMap((n) => (n.from && !n.from.row ? [n.from] : [])));
  const id = useId();
  const seen = new Map(nodes.map((n) => [n.id, n]));
  const edges: Edge[] = [
    ...nodes.flatMap((n) => n.from ? [{
      key: n.id,
      d: `M${leave(n.from)} ${port(n.from)}H${x(n) - Math.floor(side / 2) - 0.5}V${port(n)}H${x(n)}`,
      lit: n.follows || busy(n),
      busy: busy(n),
      head: n.follows ? [x(n), port(n)] as [number, number] : undefined,
    }] : []),
    // Any other link: between branches, or a second task waited for. Drawn when both are on the screen, through
    // the gap between rows, so that it passes behind no node, and in from the left like the rest.
    ...nodes.flatMap((b) => [...new Set(b.row?.item.after)].flatMap((id) => {
      const a = seen.get(id);
      if (!a || id === b.id || (b.follows && b.from!.id === id)) return [];
      return [{
        key: id + " " + b.id,
        d: `M${x(a) + width} ${port(a) + 9}H${x(a) + width + 9.5}V${b.y - GAP / 2}H${x(b) - 11.5}V${port(b) + 9}H${x(b)}`,
        lit: true,
        head: [x(b), port(b) + 9] as [number, number],
      }];
    })),
  ].sort((a, b) => Number(a.lit) - Number(b.lit));
  const across = Math.max(...nodes.map(x)) + width + side;
  const press = (n: Node, node: HTMLElement) => {
    if (n.row) return show(n.row.item);
    if (!n.from) return toGoals();
    const next = new Set(open);
    if (!next.delete(n.id)) {
      next.add(n.id);
      // On a phone the branch is off the screen to the right: bring it in.
      requestAnimationFrame(() => node.scrollIntoView?.({ inline: narrow ? "start" : "nearest", block: "nearest", behavior: "smooth" }));
    }
    setOpen(next);
  };
  const drag = useDrag();
  const ring = (n: Node) => (
    <span className={g.ring} data-finished={n.done === n.total}>
      <svg aria-hidden>
        <circle cx="50%" cy="50%" />
        {!!n.done && <circle className={g.done} cx="50%" cy="50%" pathLength={100} strokeDasharray={`${(100 * n.done) / n.total!} 100`} />}
      </svg>
      {!!n.total && <b>{n.done}<i>/{n.total}</i></b>}
    </span>
  );
  return (
    <div className={g.canvas} {...drag}>
      <div className={g.world} ref={world} style={{ width: across, height }}>
        <svg width={across} height={height} className={g.wires}>
          <linearGradient id={id + "in"}><stop /><stop offset="1" stopColor="white" /></linearGradient>
          {/* A link to a task of the first row runs above it. */}
          <mask id={id} maskUnits="userSpaceOnUse" x={0} y={-GAP} width={across} height={height + GAP}>
            <rect y={-GAP} width={across} height={height + GAP} fill="white" />
            {[...titled].map((n) => <rect key={n.id} x={leave(n)} y={port(n) - GAP / 2} width={x(n) + width - leave(n)} height={GAP} fill={`url(#${id}in)`} />)}
          </mask>
          {/* A line is one pixel wide about a pixel's centre: verticals are given there, the shift puts the rest. */}
          <g transform="translate(0 .5)">
            {/* Each layer is laid down whole, so lines that share a trunk do not add up into a thick one. */}
            <g mask={`url(#${id})`}>
              <g>{edges.map((e) => <path key={e.key} d={e.d} data-lit={e.lit || undefined} />)}</g>
              <g className={g.run}>{edges.filter((e) => e.busy).map((e) => <path key={e.key} d={e.d} />)}</g>
            </g>
            {edges.map((e) => e.head && <polygon key={e.key} points={`${e.head[0]},${e.head[1]} ${e.head[0] - 7},${e.head[1] - 4} ${e.head[0] - 7},${e.head[1] + 4}`} />)}
          </g>
        </svg>
        {nodes.map((n) => {
          const button = (
            <button type="button" className={g.main} aria-expanded={!n.row && n.from ? open.has(n.id) : undefined}
              onClick={(e) => press(n, e.currentTarget.closest<HTMLElement>("[data-id]")!)}>
              {n.row && <span className={g.face}>{n.row.owners[0] && <Portrait member={n.row.owners[0]} />}</span>}
              <strong>{n.title}</strong>
              {n.row ? <span className={g.word}><State status={n.row.item.status} /></span> : ring(n)}
            </button>
          );
          return (
            <div key={n.id} data-id={n.id} className={g.node} data-kind={n.row ? "task" : n.from ? "sub" : "goal"}
              data-status={n.row?.item.status} data-open={open.has(n.id) || undefined} data-busy={busy(n) || undefined}
              style={{ left: x(n), top: n.y, width }}>
              {n.row ? <CutFrame as="div" className={g.frame}>{button}</CutFrame> : button}
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** A finger and a touchpad scroll the canvas by themselves; this adds dragging it with the mouse. */
function useDrag() {
  const moved = useRef(0);
  return {
    onPointerDown: () => { moved.current = 0; },
    onPointerMove: (e: PointerEvent<HTMLDivElement>) => {
      if (e.pointerType !== "mouse" || !(e.buttons & 1)) return;
      moved.current += Math.abs(e.movementX) + Math.abs(e.movementY);
      if (moved.current <= 6) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      e.currentTarget.scrollBy(-e.movementX, -e.movementY);
    },
    // A click from the keyboard has no detail: an earlier drag does not take it.
    onClickCapture: (e: { detail: number; stopPropagation(): void }) => { if (e.detail && moved.current > 6) e.stopPropagation(); },
  };
}
