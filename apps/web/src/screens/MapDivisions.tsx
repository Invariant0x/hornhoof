import { say } from '@hornhoof/protocol';
import { useLanguage, useT } from '../i18n';
import type { DivisionLayout } from '../map-divisions';
import type { OrgDivision } from '../types';
import { Chip } from '../ui/Chip';
import { Edge } from '../ui/Edge';
import { toD } from '../ui/wires';
import { arrowD } from './schema';

export function DivisionFrame({ division, layout, onOpenAgent }: { division: OrgDivision; layout: DivisionLayout; onOpenAgent(id: string): void }) {
  const t = useT();
  const { language } = useLanguage();
  const { frame, manager } = layout;
  const agent = division.manager;
  return (
    <div className="frame division" role="group" aria-label={t.map.division(division.name, layout.cards.length)} style={{ left: frame.x, top: frame.y, width: frame.w, height: frame.h }}>
      <Edge cut={14} corner>
        <span className="fh">
          <span className="fn">{division.name}</span>
          {agent && <span className="fa">{say(agent.title, language)}</span>}
          <span className="fc">{t.map.departments(layout.cards.length)}</span>
        </span>
      </Edge>
      {agent && manager && (
        <div className="slayer">
          <Chip e={agent} x={manager.x - frame.x} y={manager.y - frame.y} h={manager.h} on={false} flash={false} onOpen={() => onOpenAgent(agent.id)} />
        </div>
      )}
    </div>
  );
}

/* Pipeline arrows use the same drawing as a department's schema. */
export function DivisionLines({ lines }: { lines: DivisionLayout['lines'] }) {
  return lines.map(l => {
    const path = toD(l.pts);
    return (
      <g key={`${l.kind}:${l.from}:${l.to}`} data-flow={`${l.from}:${l.to}`}>
        <path className="ko" d={path} />
        <path className={l.kind === 'return' ? 'rl' : 'pl'} d={path} />
        <path className={l.kind === 'return' ? 'rah' : 'ah'} d={arrowD(l.pts)} />
      </g>
    );
  });
}
