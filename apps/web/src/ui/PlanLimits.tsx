import { modelGroup, type LimitGroup } from '@hornhoof/protocol';
import type { ReactNode } from 'react';
import { Phrase, useLanguage, useT } from '../i18n';
import type { Limits, SubView } from '../types';
import { Bar, percent, Share } from './Bar';
import { Meter } from './CardBlocks';
import { Gauge, Part } from './Cards';
import { ResetTime, ResetWords, resetDurationAt } from './reset';
import { clock, limitStateNow, MAIN_WINDOWS, mainLimitGroup, readBefore, readingAge, readingTime, windowName, windowParts } from './subscription';
import { keepUnits } from './units';

/* A window's name whole, in the direction of its own words, with its number and unit in one piece that reads left to right,
   so a page laid out right to left keeps «7 days, Opus» as it reads, and the number never wraps away from its unit. */
function WindowName({ name }: { name: string }) {
  const t = useT();
  const [piece, words] = windowParts(t, name);
  return <bdi>{piece && <bdi dir="ltr">{keepUnits(piece)}</bdi>}{words}</bdi>;
}

/* A window of a part of the plan's limits: the window, its used share where it is known, and when it resets. */
function windowUse(limits: Limits | null, name: string) {
  const w = limits?.windows.find(w => w.name === name);
  return { w, used: w?.utilization ?? null, at: w?.resetsAt ?? null };
}

/* What a window with no known share says: that the plan does not have it where the plan names every window it has, else a
   dash, as it was never read. */
function NoShare({ limits, named }: { limits: Limits | null; named: boolean }) {
  const t = useT();
  if (limits?.complete && !named) return <>{t.subs.notOnPlan}</>;
  return <span role="img" aria-label={t.subs.noReading} title={t.subs.noReading}>{'\u2013'}</span>;
}

/* How long ago an old reading was taken, its full time in the tooltip. */
function Age({ at, now }: { at: string; now: number }) {
  const t = useT();
  const { language } = useLanguage();
  return <bdi title={readingTime(t, language, at)}>{keepUnits(readingAge(t, at, now))}</bdi>;
}

function LimitGauge({ sub, name, limits, now }: { sub: SubView; name: string; limits: Limits | null; now: number }) {
  const t = useT();
  const { w, used, at } = windowUse(limits, name);
  const old = readBefore(sub, at, now);
  const figure = used === null ? <NoShare limits={limits} named={Boolean(w)} /> : <bdi dir="ltr"><Share>{`${percent(used)}%`}</Share></bdi>;
  const under = w && (old && used !== null ? <Age at={old} now={now} /> : <ResetTime at={w.resetsAt} now={now} />);
  return <Gauge label={<WindowName name={name} />} figure={figure} unit={used === null ? undefined : t.cards.used} empty={used === null} used={used} sub={under} />;
}

/* The gauges of the plan's limits as a whole, or of one group of its models. */
function Gauges({ sub, limits, now }: { sub: SubView; limits: Limits | null; now: number }) {
  const t = useT();
  const state = limitStateNow(sub, limits, now);
  const names = [...MAIN_WINDOWS, ...(limits?.windows ?? []).filter(w => !MAIN_WINDOWS.includes(w.name) && w.utilization !== null).map(w => w.name)];
  return <div className="gauges" role="group" aria-label={state.reached ? t.subs.limitReached(resetDurationAt(t, state.resetsAt, now)) : t.subs.limits}>{names.map(name => <LimitGauge key={name} sub={sub} name={name} limits={limits} now={now} />)}</div>;
}

/* A group's limits read as the plan's own: its windows, its state, and whether it names every window it has. */
const groupLimits = (group: LimitGroup): Limits => ({ status: group.status, windows: group.windows, ...(group.complete !== undefined ? { complete: group.complete } : {}) });

/* The groups of models the plan keeps its limits by, as its provider names them; none for a plan with one limit for all. */
const groupsOf = (limits: Limits | null): LimitGroup[] => limits?.groups ?? [];

/* The plan's limits on an employee's card: those of the group of its model where the plan keeps them by group, each
   group where its model is of none known, else the plan's. */
export function LimitMeters({ sub, now, model }: { sub: SubView; now: number; model?: string }) {
  const t = useT();
  if (sub.kind === 'api_key') return <p className="part-note">{t.subs.noPlanLimits}</p>;
  const { limits } = sub;
  const groups = groupsOf(limits);
  if (!groups.length) return <Gauges sub={sub} limits={limits} now={now} />;
  const own = modelGroup(groups, model);
  return <GroupParts sub={sub} groups={own ? [own] : groups} now={now} />;
}

/* Each group's limits in a part of its own, under the group's name. */
function GroupParts({ sub, groups, now }: { sub: SubView; groups: LimitGroup[]; now: number }) {
  const t = useT();
  return <>{groups.map(group => <Part key={group.name} title={t.subs.groupLimits(group.name)}><Gauges sub={sub} limits={groupLimits(group)} now={now} /></Part>)}</>;
}

/* Whether this window is one that stops the plan now: of the windows at their end that have not started over, as the
   plan's state counts them, or the one the state waits for where none says it is at its end. */
function stops(limits: Limits | null, name: string, state: { reached: boolean; resetsAt: string | null }, now: number): boolean {
  const startedOver = (at: string | null) => at !== null && Date.parse(at) <= now;
  const open = (w: Limits['windows'][number]) => (w.utilization === null || w.utilization >= 1) && !startedOver(w.resetsAt);
  const window = limits?.windows.find(w => w.name === name);
  if (!state.reached || !window) return false;
  return limits!.windows.some(open) ? open(window) : window.resetsAt === state.resetsAt;
}

/* What a window of the head says under its bar: that it is at its end and until when, how long ago an old reading was
   taken, or when it starts over. */
function HeadReset({ at, old, full, now }: { at: string | null; old: string | null; full: boolean; now: number }) {
  const t = useT();
  if (old) return <Age at={old} now={now} />;
  if (full) return <bdi>{keepUnits(t.subs.limitReached(resetDurationAt(t, at, now)))}</bdi>;
  return <ResetTime at={at} now={now} />;
}

type HeadWindow = { sub: SubView; name: string; label: ReactNode; limits: Limits | null; now: number };

/* One window of the plan's limits in the head of its card (#2223): its name, its share as one number at the end, its bar,
   and when it starts over. A window at its end says so in the warning colour; one read long ago keeps its number and says
   how old it is. */
function HeadLimit({ sub, name, label, limits, now }: HeadWindow) {
  const { w, used, at } = windowUse(limits, name);
  const old = used === null ? null : readBefore(sub, at, now);
  const full = !old && stops(limits, name, limitStateNow(sub, limits, now), now);
  return (
    <dl className={full ? 'pl-limit full' : 'pl-limit'}>
      <dt>{label}</dt>
      <dd className={used === null ? 'pl-value na' : 'pl-value'}>{used === null ? <NoShare limits={limits} named={Boolean(w)} /> : <bdi dir="ltr"><Share>{`${percent(used)}%`}</Share></bdi>}</dd>
      {/* A window with no known share keeps its bar's room, so the lines of the windows stay level. */}
      <dd className="pl-bar">{used !== null && <Meter used={used} warn={full} />}</dd>
      {w && <dd className="pl-reset"><HeadReset at={w.resetsAt} old={old} full={full} now={now} /></dd>}
    </dl>
  );
}

const windowNames = (limits: Limits | null) => [...MAIN_WINDOWS, ...(limits?.windows ?? []).filter(w => !MAIN_WINDOWS.includes(w.name) && w.utilization !== null).map(w => w.name)];

/* The limits in the head of a plan's card, a block for each window; a plan that keeps them by groups of models has the
   windows of each group, under the group's name. */
export function PlanHeadLimits({ sub, now }: { sub: SubView; now: number }) {
  const t = useT();
  if (sub.kind === 'api_key') return <p className="pl-none">{t.subs.noPlanLimits}</p>;
  const groups = groupsOf(sub.limits);
  const whole = limitStateNow(sub, sub.limits, now);
  return (
    <div className="pl" role="group" aria-label={whole.reached ? t.subs.limitReached(resetDurationAt(t, whole.resetsAt, now)) : t.subs.limits}>
      {groups.length
        ? groups.flatMap(group => windowNames(groupLimits(group)).map(name => <HeadLimit key={`${group.name}-${name}`} sub={sub} name={name} limits={groupLimits(group)} now={now} label={<bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group.name}</bdi>, <WindowName name={name} />]} /></bdi>} />))
        : windowNames(sub.limits).map(name => <HeadLimit key={name} sub={sub} name={name} limits={sub.limits} now={now} label={<WindowName name={name} />} />)}
    </div>
  );
}

/* The main windows of these limits whose used share is known. */
const knownShares = (limits: Limits | null) => MAIN_WINDOWS.flatMap(name => {
  const { used, at } = windowUse(limits, name);
  return used === null ? [] : [{ name, used, at }];
});

/* Those shares in one line, and how long ago they were read where the reading is old. */
function Shares({ sub, shares, now }: { sub: SubView; shares: ReturnType<typeof knownShares>; now: number }) {
  const t = useT();
  const old = shares.map(share => readBefore(sub, share.at, now)).find(Boolean);
  return <>
    {shares.length > 0 && <bdi>{shares.map(share => `${windowName(t, share.name)} ${percent(share.used)}%`).join(', ')}</bdi>}
    {old && <Age at={old} now={now} />}
  </>;
}

/* A plan's limits in one line, as the row of a plan on a machine's card says them: each main window with its share, the
   age of an old reading, and until when the plan waits while it is at its end, of whichever window, with no share known
   too. ready: the plan works on the machine; an offline one, or one that waits for a person, says no limit, as its state
   says more. Nothing for an API connection, or while there is nothing to say. */
export function LimitSummary({ sub, now, ready }: { sub: SubView; now: number; ready: boolean }) {
  const t = useT();
  const { language } = useLanguage();
  if (sub.kind === 'api_key') return null;
  const main = mainLimitGroup(sub, sub.limits?.groups);
  const shares = knownShares(main ? groupLimits(main) : sub.limits);
  const state = limitStateNow(sub, sub.limits, now);
  const until = ready && state.reached;
  if (!shares.length && !until) return null;
  return (
    <span className="pl-line">
      <Shares sub={sub} shares={shares} now={now} />
      {until && <span className="warn">{t.cards.limitUntil(clock(language, state.resetsAt))}</span>}
    </span>
  );
}

/* A window's used share, then when it resets, as one phrase of the dictionary, whole in the direction of its words: the
   separator stays by the share it follows. A share that is no longer current gives how long ago it was read in place of
   the reset. */
function UsedAndReset({ sub, used, at, now }: { sub: SubView; used: number; at: string | null; now: number }) {
  const t = useT();
  const share = <b><bdi dir="ltr">{`${percent(used)}%`}</bdi></b>;
  const old = readBefore(sub, at, now);
  if (old) return <Phrase words={t.subs.usedAgo} values={[share, <Age at={old} now={now} />]} />;
  return <Phrase words={t.subs.usedAndReset} values={[share, <ResetWords at={at} now={now} />]} />;
}

/* One window of the plan's limits in the list: its used share, then when it resets. */
function LimitLine({ sub, name, limits, now }: { sub: SubView; name: string; limits: Limits | null; now: number }) {
  const { w, used, at } = windowUse(limits, name);
  if (used === null) return <span className="cell-na"><NoShare limits={limits} named={Boolean(w)} /></span>;
  return <span className="cell-lim"><Bar used={used} /><span><bdi><UsedAndReset sub={sub} used={used} at={at} now={now} /></bdi></span></span>;
}

/* One window of the plan's main model group in the list: its bar when known, then the group's name, share and reset. */
function GroupLine({ sub, name, limits, now, group }: { sub: SubView; name: string; limits: Limits; now: number; group: string }) {
  const t = useT();
  const { w, used, at } = windowUse(limits, name);
  if (used === null) {
    return <span className="cell-na"><bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <NoShare limits={limits} named={Boolean(w)} />]} /></bdi></span>;
  }
  return <span className="cell-lim"><Bar used={used} /><span><bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <UsedAndReset sub={sub} used={used} at={at} now={now} />]} /></bdi></span></span>;
}

export function LimitCell({ sub, name, now }: { sub: SubView; name: string; now: number }) {
  const t = useT();
  if (sub.kind === 'api_key') return <span className="cell-na">{t.subs.noPlanLimits}</span>;
  const { limits } = sub;
  const main = mainLimitGroup(sub, limits?.groups);
  if (!main) return <LimitLine sub={sub} name={name} limits={limits} now={now} />;
  return <GroupLine sub={sub} name={name} limits={groupLimits(main)} now={now} group={main.name} />;
}

