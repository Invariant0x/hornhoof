import { Fragment, useId, type ReactNode } from 'react';
import { Edge } from './Edge';
import { MachineMark } from './Cards';
import { percent } from './Bar';

/* The head of a machine's and a plan's card (#2223): one wrapping row of the mark and the name, then the state and what
   else the card says of them, and at the end edge what stands apart. */
export function CardTop({ mark, name, under, children, aside }: { mark: ReactNode; name: ReactNode; under?: ReactNode; children?: ReactNode; aside?: ReactNode }) {
  return (
    <header className="cv-head">
      <div className="cv-ident">
        <div className="cv-title">{mark}<div><h3>{name}</h3>{under && <small>{under}</small>}</div></div>
        {children}
      </div>
      {aside}
    </header>
  );
}

/* The one block every tab of a machine's and a plan's card is made of (#2223): its title and buttons in one row, then its
   body. The blocks of a tab stand in two columns where the panel is wide, a wide one and a last one without a partner
   across both. */
export function Blocks({ children }: { children: ReactNode }) {
  return <div className="cb-blocks">{children}</div>;
}

/* status: a word that stands in the title row; actions: its buttons, the main one first, a destructive one last. */
export function Block({ title, status, actions, wide = false, children }: { title: ReactNode; status?: ReactNode; actions?: ReactNode; wide?: boolean; children?: ReactNode }) {
  const id = useId();
  return (
    <section className={wide ? 'cb-block wide' : 'cb-block'} aria-labelledby={id}>
      <Edge className="cb-frame" cut={8}>
        <header className="cb-head">
          <div className="cb-title"><h4 id={id}>{title}</h4>{status}</div>
          {actions && <div className="cb-acts">{actions}</div>}
        </header>
        <div className="cb-body">{children}</div>
      </Edge>
    </section>
  );
}

/* One row of a block: its key, its name in the shared column of names, and its value. */
export type Row = [key: string, label: ReactNode, value: ReactNode];

export function Rows({ rows }: { rows: (Row | false | null | undefined)[] }) {
  const shown = rows.filter((row): row is Row => Boolean(row));
  if (!shown.length) return null;
  /* A name made of several pieces, such as one with a plan's name in it, stays one run of words. */
  return <dl className="cb-rows">{shown.map(([key, label, value]) => <Fragment key={key}><dt>{typeof label === 'string' ? label : <span>{label}</span>}</dt><dd>{value}</dd></Fragment>)}</dl>;
}

/* Two short lists of a wide block as equal halves, so their names stand under the names of the two blocks above. late: a
   half holds three radio buttons, so the halves need a wider block. */
export function Halves({ late = false, children }: { late?: boolean; children: ReactNode }) {
  return <div className={late ? 'cb-halves late' : 'cb-halves'}>{children}</div>;
}

/* What is wrong, under the rows, so rows of neighbouring blocks stay level. */
export function Warning({ children }: { children: ReactNode }) {
  return <p className="cb-warn" role="status">{children}</p>;
}

/* The one empty block of a card (style book 1.7): an icon, what is empty and why. */
export function EmptyBlock({ mark = <MachineMark />, title, hint }: { mark?: ReactNode; title: string; hint?: string }) {
  return (
    <Edge className="cb-empty" cut={8}>
      {mark}
      <b>{title}</b>
      {hint && <span dir="auto">{hint}</span>}
    </Edge>
  );
}

/* A share as a thin bar, in the warning colour only where it is a problem: a window of a limit that is full, or a disk
   that is short of space. */
export function Meter({ used, warn = false }: { used: number; warn?: boolean }) {
  return <span className={warn ? 'cb-bar warn' : 'cb-bar'} aria-hidden="true"><i style={{ inlineSize: `${percent(Math.min(1, Math.max(0, used)))}%` }} /></span>;
}
