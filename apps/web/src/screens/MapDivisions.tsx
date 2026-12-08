import { useT } from '../i18n';
import type { ArrangedDivision } from '../map-arrange';
import type { OrgDivision } from '../types';
import { Chip } from '../ui/Chip';
import { Edge } from '../ui/Edge';
import { toD } from '../ui/wires';
import { arrowD } from './schema';

/* The divisions of the company map (#2470), drawn as a department's schema draws its roles: a frame with the division's name
   and how many departments it holds, its project manager's chip at the top, and the lines of its pipelines between the cards
   of its departments, a hand-off with its arrow and a return back under the row. The cards are the map's own, drawn with
   every other department's; the people beside a division are the map's department people. */
export function MapDivisions({ divisions, views, onOpenAgent }: { divisions: readonly ArrangedDivision[]; views: readonly OrgDivision[]; onOpenAgent?(id: string): void }) {
  const t = useT();
  return divisions.map(d => {
    const view = views.find(v => v.id === d.id)!;
    const { frame, manager } = d.layout;
    return (
      <div key={d.id} className="frame division" role="group" aria-label={t.map.division(view.name, view.departmentIds.length)} style={{ left: frame.x, top: frame.y, width: frame.w, height: frame.h }}>
        <Edge cut={14} corner>
          <span className="fh">
            <span className="fn">{view.name}</span>
            <span className="fc">{t.map.departments(view.departmentIds.length)}</span>
          </span>
        </Edge>
        {view.manager && manager && (
          <div className="slayer">
            <Chip e={view.manager} x={manager.x - frame.x} y={manager.y - frame.y} h={manager.h} on={false} flash={false} onOpen={() => onOpenAgent?.(view.manager!.id)} />
          </div>
        )}
      </div>
    );
  });
}

/* The lines of the divisions' pipelines, in the map's layer of lines: knocked out of what runs under them, as a department's
   schema draws its pipeline. */
export function DivisionLines({ divisions }: { divisions: readonly ArrangedDivision[] }) {
  return divisions.flatMap(d =>
    d.layout.lines.map(l => {
      const path = toD(l.pts);
      return (
        <g key={`${d.id}:${l.kind}:${l.from}:${l.to}`} data-flow={`${l.from}:${l.to}`}>
          <path className="ko" d={path} />
          <path className={l.kind === 'return' ? 'rl' : 'pl'} d={path} />
          <path className={l.kind === 'return' ? 'rah' : 'ah'} d={arrowD(l.pts)} />
        </g>
      );
    }),
  );
}
