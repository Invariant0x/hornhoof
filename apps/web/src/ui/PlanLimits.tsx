import { limitState, modelGroup, type LimitGroup } from '@hornhoof/protocol';
import { Phrase, useLanguage, useT, type Messages } from '../i18n';
import type { Limits, SubView } from '../types';
import { Bar, percent, Share } from './Bar';
import { Gauge, Part } from './Cards';
import { ResetTime, ResetWords, resetDurationAt } from './reset';
import { MAIN_WINDOWS, readBefore, readingAge, readingTime, windowParts, type LimitWords } from './subscription';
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

/* Words about a plan's limit, the exact time it ends in their tooltip, after the plan's owner where a line names one. */
export function LimitSaid({ said, owner }: { said: LimitWords; owner?: string }) {
  return <>{owner && `${owner}, `}<span title={said.title}>{said.words}</span></>;
}

/* How long ago an old reading was taken, its full time in the tooltip. */
export function Age({ at, now }: { at: string; now: number }) {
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

/* Whether a window was told of: its share, or when it resets. */
const told = (w: Limits['windows'][number]) => w.utilization !== null || w.resetsAt !== null;

/* Whether nobody told of a window, so it is shown nowhere (#2339): limits that told of another, or that refuse, say
   nothing of it. A complete reading without the window says the plan has none, and limits never read keep their dash. */
function untold(limits: Limits | null, name: string): boolean {
  if (!limits) return false;
  const w = limits.windows.find(w => w.name === name);
  if (w ? told(w) : limits.complete) return false;
  return limits.status === 'rejected' || limits.windows.some(told);
}

/* The windows a card draws: five hours, seven days and any other with a share, but none that nobody told of. */
function shownNames(limits: Limits | null): string[] {
  const others = (limits?.windows ?? []).filter(w => !MAIN_WINDOWS.includes(w.name) && w.utilization !== null).map(w => w.name);
  return [...MAIN_WINDOWS, ...others].filter(name => !untold(limits, name));
}

/* Whether the plan or its group is at its limit with no full window, so no bar of these limits says so. */
const unshown = (reached: boolean, limits: Limits | null) => reached && !limits?.windows.some(w => (w.utilization ?? 0) >= 1);

/* That these limits stop turns now, in words, or null while they do not. */
function refusal(t: Messages, sub: SubView, limits: Limits | null, now: number): string | null {
  const state = limitState({ limits, limitsUpdatedAt: sub.limitsUpdatedAt }, now);
  return state.reached ? t.subs.limitReached(resetDurationAt(t, state.resetsAt, now)) : null;
}

/* The refusal in words where no bar of these limits shows it. */
function RefusalNote({ words, limits }: { words: string | null; limits: Limits | null }) {
  return words && unshown(true, limits) ? <p className="part-note">{words}</p> : null;
}

/* The gauges of the plan's limits as a whole, or of one group of its models. */
function Gauges({ sub, limits, now }: { sub: SubView; limits: Limits | null; now: number }) {
  const t = useT();
  const refused = refusal(t, sub, limits, now);
  const names = shownNames(limits);
  return <><RefusalNote words={refused} limits={limits} />{names.length > 0 && <div className="gauges" role="group" aria-label={refused ?? t.subs.limits}>{names.map(name => <LimitGauge key={name} sub={sub} name={name} limits={limits} now={now} />)}</div>}</>;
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

/* The plan card's limits: one part for each group of models the plan keeps its limits by, under the group's own name,
   else one for the plan. */
export function PlanLimitParts({ sub, now }: { sub: SubView; now: number }) {
  const t = useT();
  const groups = sub.kind === 'api_key' ? undefined : sub.limits?.groups;
  if (!groups?.length) return <Part title={t.subs.limits}><LimitMeters sub={sub} now={now} /></Part>;
  return <GroupParts sub={sub} groups={groups} now={now} />;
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

/* One window of the plan's limits in the list: its used share, then when it resets. held: the plan is at its limit and
   no window of it shows that, so a window with no share says it, as one of a group does. */
function LimitLine({ sub, name, limits, now, held }: { sub: SubView; name: string; limits: Limits | null; now: number; held: boolean }) {
  const { w, used, at } = windowUse(limits, name);
  if (used === null) return held ? <HeldCell group={undefined} /> : <span className="cell-na"><NoShare limits={limits} named={Boolean(w)} /></span>;
  return <span className="cell-lim"><Bar used={used} /><span><bdi><UsedAndReset sub={sub} used={used} at={at} now={now} /></bdi></span></span>;
}

/* What a window of a group says with no share. held: the group is at its limit and no window of it shows that, so this
   one says it. */
function NoGroupShare({ held, limits, named }: { held: boolean; limits: Limits; named: boolean }) {
  const t = useT();
  return held ? <>{t.cards.limitUntil(null)}</> : <NoShare limits={limits} named={named} />;
}

/* One window of the model group shown for the plan in the list: its bar when known, then the group's name, share and
   reset. */
function GroupLine({ sub, name, limits, now, group, held }: { sub: SubView; name: string; limits: Limits; now: number; group: string; held: boolean }) {
  const t = useT();
  const { w, used, at } = windowUse(limits, name);
  if (used === null) {
    return <span className="cell-na"><bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <NoGroupShare held={held} limits={limits} named={Boolean(w)} />]} /></bdi></span>;
  }
  return <span className="cell-lim"><Bar used={used} /><span><bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <UsedAndReset sub={sub} used={used} at={at} now={now} />]} /></bdi></span></span>;
}

/* That the plan or the model group shown is at its limit, in a cell whose window nobody told of. */
function HeldCell({ group }: { group: string | undefined }) {
  const t = useT();
  const words = t.cards.limitUntil(null);
  return <span className="cell-na"><bdi>{group ? <Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, words]} /> : words}</bdi></span>;
}

/* A window's cell in the list, of the plan or of the model group shown: empty where nobody told of the window, but for the
   words that the limit is reached where no window shows it. */
function WindowCell({ sub, name, limits, group, held, now }: { sub: SubView; name: string; limits: Limits | null; group: string | undefined; held: boolean; now: number }) {
  if (untold(limits, name)) return held ? <HeldCell group={group} /> : null;
  if (group === undefined) return <LimitLine sub={sub} name={name} limits={limits} now={now} held={held} />;
  return <GroupLine sub={sub} name={name} limits={limits!} now={now} group={group} held={held} />;
}

export function LimitCell({ sub, name, now }: { sub: SubView; name: string; now: number }) {
  const t = useT();
  if (sub.kind === 'api_key') return <span className="cell-na">{t.subs.noPlanLimits}</span>;
  const { group, reached } = limitState(sub, now);
  const limits = group ? groupLimits(group) : sub.limits;
  return <WindowCell sub={sub} name={name} limits={limits} group={group?.name} held={unshown(reached, limits)} now={now} />;
}

