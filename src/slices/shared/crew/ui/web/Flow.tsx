import { Fragment, type HTMLAttributes, type ReactNode } from "react";
import { ChevronDown, ChevronUp, Users } from "lucide-react";
import { Button } from "#controls";
import type { Member } from "@contract";
import { useCrewCopy } from "./crewCopy";
import css from "./flow.module.css";

// F100: the computers of a subscription, or the subscriptions of a computer, with thin lines into the one badge
// that counts their agents. A press on it opens the list under the row.

export type Line = {
  id: string;
  icon: ReactNode;
  name: string;
  people: Member[];
  open?: () => void;
  props?: HTMLAttributes<HTMLElement>;
};

/** A line runs from its row to the middle of the column, turning with a small curve. */
function path(y: number, middle: number) {
  if (Math.abs(y - middle) < 1) return `M0 ${y}H28`;
  const turn = Math.min(6, Math.abs(middle - y) / 2);
  const way = y < middle ? 1 : -1;
  // The upright stands on a pixel's centre.
  return `M0 ${y}H${12.5 - turn}Q12.5 ${y} 12.5 ${y + way * turn}V${middle - way * turn}Q12.5 ${middle} ${12.5 + turn} ${middle}H28`;
}

const ROW = 26;

export function Flow({ lines, opened, toggle, label, after }: {
  lines: Line[];
  opened: boolean;
  toggle: () => void;
  label: string;
  /** What stands after the badge. */
  after?: ReactNode;
}) {
  const words = useCrewCopy();
  const sum = lines.reduce((all, line) => all + line.people.length, 0);
  const height = ROW * lines.length;
  return (
    <span className={css.flow} data-flow>
      <span className={css.names}>
        {lines.map((line) => (
          <span key={line.id} className={css.line} data-off={!line.people.length} {...line.props}>
            {line.icon}
            {line.open ? (
              <button type="button" onClick={line.open}>{line.name}</button>
            ) : (
              <span>{line.name}</span>
            )}
            {lines.length > 1 && line.people.length > 0 && <em>{line.people.length}</em>}
            {sum > 0 && <i />}
          </span>
        ))}
      </span>
      {sum > 0 ? (
        <Fragment>
          <svg className={css.net} style={{ height }} viewBox={`0 0 34 ${height}`} preserveAspectRatio="none" aria-hidden>
            {/* Half a pixel down, a stroke covers the same pixel row as the line that ends beside its name. */}
            <g transform="translate(0 .5)">
              {/* The lines share the way into the badge: the empty ones are drawn first, under the bright ones. */}
              {[...lines.entries()].sort(([, a], [, b]) => a.people.length - b.people.length).map(([i, line]) => (
                <path key={line.id} data-off={!line.people.length} d={path(i * ROW + ROW / 2, height / 2)} />
              ))}
              <path className={css.tip} d={`M34 ${height / 2}l-6-3.2v6.4z`} />
            </g>
          </svg>
          <Button className={css.badge} aria-expanded={opened} aria-label={`${label}: ${sum} ${words.agentsWord(sum)}`} onClick={toggle}>
            <Users aria-hidden />
            <b>{sum}</b>
            <span>{words.agentsWord(sum)}</span>
            {opened ? <ChevronUp aria-hidden /> : <ChevronDown aria-hidden />}
          </Button>
        </Fragment>
      ) : (
        <span className={css.none}>{words.emptyAssignment}</span>
      )}
      {after}
    </span>
  );
}
