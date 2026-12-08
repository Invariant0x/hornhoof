import { limitState, modelGroup, type LimitGroup, type PlanLimit } from '@hornhoof/protocol';
import type { ReactNode } from 'react';
import { Phrase, useLanguage, useT, type Messages } from '../i18n';
import type { Limits, PlanQuota, SubView } from '../types';
import { Bar, fullness, percent, Share } from './Bar';
import { Block, Rows, type Row } from './CardBlocks';
import { Gauge, Part } from './Cards';
import { ResetTime, ResetWords, resetDurationAt } from './reset';
import { clock, holdingWords, MAIN_WINDOWS, probeOf, readBefore, readingAge, readingTime, windowName, windowParts, type LimitWords } from './subscription';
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

/* When Hornhoof checks these limits again, where their provider refused a turn and said no time they start over. */
const probeAtOf = (limits: Limits | null): string | null => limits?.probeAt ?? null;

/* What a window with no known share says: that the plan does not have it where the plan names every window it has, else a
   dash, as it was never read. */
function NoShare({ limits, named }: { limits: Limits | null; named: boolean }) {
  const t = useT();
  if (limits?.complete && !named) return <>{t.subs.notOnPlan}</>;
  return <span role="img" aria-label={t.subs.noReading} title={t.subs.noReading}>{'\u2013'}</span>;
}

/* Words about a plan's limit, the exact time it ends in their tooltip. */
function LimitSaid({ said }: { said: LimitWords }) {
  return <span title={said.title}>{said.words}</span>;
}

/* How long ago an old reading was taken, its full time in the tooltip. */
export function Age({ at, now }: { at: string; now: number }) {
  const t = useT();
  const { language } = useLanguage();
  return <bdi title={readingTime(t, language, at)}>{keepUnits(readingAge(t, at, now))}</bdi>;
}

/* What a window of an employee's card says under its bar: where the plan waits on it, that the limit is reached and
   until when, in the words of the plan's card; else how long ago an old reading was taken, or when it starts over. */
function GaugeUnder({ sub, used, at, waits, now, probe }: { sub: SubView; used: number | null; at: string | null; waits: boolean; now: number; probe: string | null }) {
  if (waits) return <span className="limit-held"><HeadReset at={at} old={null} full now={now} probe={probe} /></span>;
  const old = used === null ? null : readBefore(sub, at, now);
  return old ? <Age at={old} now={now} /> : <ResetTime at={at} now={now} />;
}

function LimitGauge({ sub, name, limits, now }: { sub: SubView; name: string; limits: Limits | null; now: number }) {
  const t = useT();
  const { w, used, at } = windowUse(limits, name);
  const waits = saysStop(sub, name, limits, now);
  const figure = used === null ? <NoShare limits={limits} named={Boolean(w)} /> : <bdi dir="ltr"><Share>{`${percent(used)}%`}</Share></bdi>;
  const under = w && <GaugeUnder sub={sub} used={used} at={at} waits={waits} now={now} probe={probeAtOf(limits)} />;
  return <Gauge label={<WindowName name={name} />} figure={figure} unit={used === null ? undefined : t.cards.used} empty={used === null} used={used} mark={endMark(used, waits)} sub={under} />;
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

/* Whether these limits of the plan, as a whole or of one group, stop it now, as the plan's one limit state says. */
const partState = (sub: SubView, limits: Limits | null, now: number) => limitState({ limits, limitsUpdatedAt: sub.limitsUpdatedAt }, now);

/* That a limit is reached, and when it starts over or, where its provider said no time, when Hornhoof checks again. */
function reachedWords(t: Messages, limits: Limits | null, state: PlanLimit, now: number): string {
  const probe = probeOf(limits, state);
  return probe ? t.subs.limitProbe(resetDurationAt(t, probe, now)) : t.subs.limitReached(resetDurationAt(t, state.resetsAt, now));
}

/* That these limits stop turns now, in words, or null while they do not. */
function refusal(t: Messages, sub: SubView, limits: Limits | null, now: number): string | null {
  const state = partState(sub, limits, now);
  return state.reached ? reachedWords(t, limits, state, now) : null;
}

/* The refusal in words where no window of these limits shows it. */
function RefusalNote({ words }: { words: string | null }) {
  return words ? <p className="part-note limit-held">{words}</p> : null;
}

/* The words over the gauges: none where one of them says the refusal itself. */
const unsaid = (words: string | null, sub: SubView, limits: Limits | null, now: number) =>
  shownNames(limits).some(name => saysStop(sub, name, limits, now)) ? null : words;

/* The gauges of the plan's limits as a whole, or of one group of its models. */
function Gauges({ sub, limits, now }: { sub: SubView; limits: Limits | null; now: number }) {
  const t = useT();
  const refused = refusal(t, sub, limits, now);
  const names = shownNames(limits);
  return <><RefusalNote words={unsaid(refused, sub, limits, now)} />{names.length > 0 && <div className="gauges" role="group" aria-label={refused ?? t.subs.limits}>{names.map(name => <LimitGauge key={name} sub={sub} name={name} limits={limits} now={now} />)}</div>}</>;
}

/* A group's limits read as the plan's own: its windows, its state, and whether it names every window it has. */
const groupLimits = (group: LimitGroup): Limits => ({ status: group.status, windows: group.windows, ...(group.complete !== undefined ? { complete: group.complete } : {}), ...(group.probeAt ? { probeAt: group.probeAt } : {}) });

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
   taken, or when it starts over, the exact time of a reset ahead in the tooltip of its words (#2339). */
function HeadReset({ at, old, full, now, probe = null }: { at: string | null; old: string | null; full: boolean; now: number; probe?: string | null }) {
  const t = useT();
  const { language } = useLanguage();
  if (old) return <Age at={old} now={now} />;
  /* With no reset known, a limit at its end says when Hornhoof checks it again, where it will (#2149). */
  const checks = at ? null : probe;
  const until = checks ?? at;
  const left = resetDurationAt(t, until, now);
  return <bdi title={left ? clock(language, until)! : undefined}>{full ? keepUnits((checks ? t.subs.limitProbe : t.subs.limitReached)(left)) : <ResetWords at={at} now={now} />}</bdi>;
}

type HeadWindow = { sub: SubView; name: string; label: ReactNode; limits: Limits | null; now: number };

/* The mark that draws a window's bar in the pink of a limit at its end wherever the window stops the plan, though the
   share it last read is lower, as a plan refused before it is full has (#2345). */
const endMark = (used: number | null, stop: boolean) => (stop && used !== null && fullness(used) !== ' max' ? 'max' : undefined);

/* A window's bar on a plan's card and in the list, with the marks of its share and of a window that stops the plan. */
function LimitBar({ used, full }: { used: number; full: boolean }) {
  return <Bar used={used} className={endMark(used, full)} />;
}

/* One window of the plan's limits in the head of its card (#2223): its name, its share as one number at the end, its bar,
   the one the list draws (#2345), and when it starts over. A window at its end says so in the ink of that bar's pink; one
   read long ago keeps its number and says how old it is. */
function HeadLimit({ sub, name, label, limits, now }: HeadWindow) {
  const { w, used, at } = windowUse(limits, name);
  const old = used === null ? null : readBefore(sub, at, now);
  const full = !old && stops(limits, name, partState(sub, limits, now), now);
  return (
    <dl className={full ? 'pl-limit full' : 'pl-limit'}>
      <dt>{label}</dt>
      <dd className={used === null ? 'pl-value na' : 'pl-value'}>{used === null ? <NoShare limits={limits} named={Boolean(w)} /> : <bdi dir="ltr"><Share>{`${percent(used)}%`}</Share></bdi>}</dd>
      {/* A window with no known share keeps its bar's room, so the lines of the windows stay level. */}
      <dd className="pl-bar">{used !== null && <LimitBar used={used} full={full} />}</dd>
      {w && <dd className="pl-reset"><HeadReset at={w.resetsAt} old={old} full={full} now={now} probe={probeAtOf(limits)} /></dd>}
    </dl>
  );
}

/* Whether a window of the head says these limits stop the plan: one shown, at its end, with a current reading. */
function saysStop(sub: SubView, name: string, limits: Limits | null, now: number): boolean {
  const { used, at } = windowUse(limits, name);
  const old = used === null ? null : readBefore(sub, at, now);
  return !old && stops(limits, name, partState(sub, limits, now), now);
}

/* That the plan or one of its groups refuses turns, in a block of its own, where none of its windows in the head says so. */
function HeadRefusal({ sub, limits, label, now }: Omit<HeadWindow, 'name'>) {
  const state = partState(sub, limits, now);
  if (!state.reached || shownNames(limits).some(name => saysStop(sub, name, limits, now))) return null;
  return (
    <dl className="pl-limit full">
      <dt>{label}</dt>
      <dd className="pl-bar" />
      <dd className="pl-reset"><HeadReset at={state.resetsAt} probe={probeOf(limits, state)} old={null} full now={now} /></dd>
    </dl>
  );
}

/* The head's blocks of the plan's limits as a whole, or of one group of its models, under the group's name. */
function headBlocks(sub: SubView, limits: Limits | null, now: number, key: string, label: (name: string) => ReactNode, whole: ReactNode): ReactNode[] {
  return [
    ...shownNames(limits).map(name => <HeadLimit key={`${key}-${name}`} sub={sub} name={name} limits={limits} now={now} label={label(name)} />),
    <HeadRefusal key={`${key}-refusal`} sub={sub} limits={limits} label={whole} now={now} />,
  ];
}

/* The limits in the head of a plan's card, a block for each window told of; a plan that keeps them by groups of models has
   the windows of each group, under the group's name. */
export function PlanHeadLimits({ sub, now }: { sub: SubView; now: number }) {
  const t = useT();
  if (sub.kind === 'api_key') return <p className="pl-none">{t.subs.noPlanLimits}</p>;
  const groups = groupsOf(sub.limits);
  const whole = limitState(sub, now);
  return (
    <div className="pl" role="group" aria-label={whole.reached ? reachedWords(t, sub.limits, whole, now) : t.subs.limits}>
      {groups.length
        ? groups.flatMap(group => headBlocks(sub, groupLimits(group), now, group.name, name => <bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group.name}</bdi>, <WindowName name={name} />]} /></bdi>, <bdi dir="auto">{group.name}</bdi>))
        : headBlocks(sub, sub.limits, now, 'plan', name => <WindowName name={name} />, t.subs.limits)}
    </div>
  );
}

/* The main windows of these limits whose used share is known. */
const knownShares = (limits: Limits | null) => MAIN_WINDOWS.flatMap(name => {
  const { used, at } = windowUse(limits, name);
  return used === null ? [] : [{ name, used, at }];
});

/* The shares of the main windows in one line. */
function ShareWords({ shares }: { shares: ReturnType<typeof knownShares> }) {
  const t = useT();
  return shares.length > 0 ? <bdi>{shares.map(share => `${windowName(t, share.name)} ${percent(share.used)}%`).join(', ')}</bdi> : null;
}

/* Those shares in one line, and how long ago they were read where the reading is old. */
function Shares({ sub, shares, now }: { sub: SubView; shares: ReturnType<typeof knownShares>; now: number }) {
  const old = shares.map(share => readBefore(sub, share.at, now)).find(Boolean);
  return <><ShareWords shares={shares} />{old && <Age at={old} now={now} />}</>;
}

/* A plan's limits in one line, as the row of a plan on a machine's card says them: each main window of the model group
   shown for the plan with its share, the age of an old reading, and, while the plan waits at its limit, of whichever
   window, the group and when it resets, in the words every screen says it (#2339). ready: the plan works on the machine;
   an offline one, or one that waits for a person, says no limit, as its state says more. Nothing for an API connection,
   or while there is nothing to say. */
export function LimitSummary({ sub, now, ready }: { sub: SubView; now: number; ready: boolean }) {
  const t = useT();
  const { language } = useLanguage();
  if (sub.kind === 'api_key') return null;
  const state = limitState(sub, now);
  const shares = knownShares(state.group ? groupLimits(state.group) : sub.limits);
  const held = ready && state.reached ? holdingWords(t, language, { ...state, probeAt: probeOf(sub.limits, state) }, now) : null;
  if (!shares.length && !held) return null;
  return (
    <span className="pl-line">
      <Shares sub={sub} shares={shares} now={now} />
      {held && <span className="full"><LimitSaid said={held} /></span>}
    </span>
  );
}

/* How a window's cell in the list says a refusal (#2347, #2351): until when. stops: the plan waits on this window,
   which says so in place of its reset, its bar pink, as on the plan's card. under: it waits on none of the list's
   windows and none of them lacks a share the plan may have, so the last with a share says it under its own. */
type Held = { at: string | null; stops: boolean; under: boolean; probe?: string | null };

/* Whether the plan does not have this window, as a complete reading without it says: its cell says so, and nothing else. */
const notOnPlan = (limits: Limits | null, name: string) => Boolean(limits?.complete) && !windowUse(limits, name).w;

/* Where the list says it: in the windows the plan waits on; with none of them in the list, in the cells with no share of
   a window the plan may have, else under the last share. */
function heldIn(sub: SubView, name: string, limits: Limits | null, now: number): Held | null {
  const state = partState(sub, limits, now);
  if (!state.reached) return null;
  const waiting = shownNames(limits).filter(n => MAIN_WINDOWS.includes(n) && saysStop(sub, n, limits, now));
  if (waiting.length) return waiting.includes(name) ? { at: windowUse(limits, name).at, stops: true, under: false } : null;
  const blank = MAIN_WINDOWS.filter(n => windowUse(limits, n).used === null && !notOnPlan(limits, n));
  const last = MAIN_WINDOWS.filter(n => windowUse(limits, n).used !== null).at(-1) ?? MAIN_WINDOWS.at(-1);
  const speaks = blank.length ? blank.includes(name) : name === last;
  return speaks ? { at: state.resetsAt, probe: probeOf(limits, state), stops: false, under: !blank.length } : null;
}

/* That the limit is reached, and until when, in the words of the list and of a machine's card, in the ink of a limit at
   its end, the exact time of a reset ahead in the tooltip of those words. */
function HeldWords({ at, probe, now }: { at: string | null; probe?: string | null; now: number }) {
  const t = useT();
  const { language } = useLanguage();
  const said = holdingWords(t, language, { group: null, reached: true, resetsAt: at, probeAt: probe }, now);
  /* No span of its own around the words: a cell of the list draws every span of it in muted ink. */
  return <span className="limit-held"><bdi title={said.title}>{said.words}</bdi></span>;
}

/* When a window of the list starts over, or, where the plan waits on it, that the limit is reached and until when. */
function WindowReset({ at, held, now }: { at: string | null; held: Held | null; now: number }) {
  return held?.stops ? <HeldWords at={at} now={now} /> : <ResetWords at={at} now={now} />;
}

/* A window's used share, then when it resets, as one phrase of the dictionary, whole in the direction of its words: the
   separator stays by the share it follows. A share that is no longer current gives how long ago it was read in place of
   the reset. */
function UsedAndReset({ sub, used, at, held, now }: { sub: SubView; used: number; at: string | null; held: Held | null; now: number }) {
  const t = useT();
  const share = <b><bdi dir="ltr">{`${percent(used)}%`}</bdi></b>;
  const old = readBefore(sub, at, now);
  if (old) return <Phrase words={t.subs.usedAgo} values={[share, <Age at={old} now={now} />]} />;
  return <Phrase words={t.subs.usedAndReset} values={[share, <WindowReset at={at} held={held} now={now} />]} />;
}

/* A window's cell with a share: its bar, then its words, and under them the refusal where the list says it there. */
function ShareLine({ used, held, now, children }: { used: number; held: Held | null; now: number; children: ReactNode }) {
  return (
    <span className="cell-lim">
      <LimitBar used={used} full={Boolean(held?.stops)} />
      <span><bdi>{children}</bdi></span>
      {held?.under && <HeldWords at={held.at} probe={held.probe} now={now} />}
    </span>
  );
}

/* One window of the plan's limits in the list: its used share, then when it resets. held: how it says a refusal that no
   full window shows; one with no share then says it in place of its share. */
function LimitLine({ sub, name, limits, now, held }: { sub: SubView; name: string; limits: Limits | null; now: number; held: Held | null }) {
  const { w, used, at } = windowUse(limits, name);
  if (used === null) return held ? <HeldCell group={undefined} held={held} now={now} /> : <span className="cell-na"><NoShare limits={limits} named={Boolean(w)} /></span>;
  return <ShareLine used={used} held={held} now={now}><UsedAndReset sub={sub} used={used} at={at} held={held} now={now} /></ShareLine>;
}

/* What a window of a group says with no share: that the limit is reached, where this one says so. */
function NoGroupShare({ held, limits, named, now }: { held: Held | null; limits: Limits; named: boolean; now: number }) {
  return held ? <HeldWords at={held.at} probe={held.probe} now={now} /> : <NoShare limits={limits} named={named} />;
}

/* One window of the model group shown for the plan in the list: its bar when known, then the group's name, share and
   reset. */
function GroupLine({ sub, name, limits, now, group, held }: { sub: SubView; name: string; limits: Limits; now: number; group: string; held: Held | null }) {
  const t = useT();
  const { w, used, at } = windowUse(limits, name);
  if (used === null) {
    return <span className="cell-na"><bdi><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <NoGroupShare held={held} limits={limits} named={Boolean(w)} now={now} />]} /></bdi></span>;
  }
  return <ShareLine used={used} held={held} now={now}><Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, <UsedAndReset sub={sub} used={used} at={at} held={held} now={now} />]} /></ShareLine>;
}

/* That the plan or the model group shown is at its limit, in a cell whose window nobody told of. */
function HeldCell({ group, held, now }: { group: string | undefined; held: Held; now: number }) {
  const t = useT();
  const words = <HeldWords at={held.at} probe={held.probe} now={now} />;
  return <span className="cell-na"><bdi>{group ? <Phrase words={t.subs.groupShare} values={[<bdi dir="auto">{group}</bdi>, words]} /> : words}</bdi></span>;
}

/* A window's cell in the list, of the plan or of the model group shown: empty where nobody told of the window, but for the
   words that the limit is reached where this cell says them. */
function WindowCell({ sub, name, limits, group, held, now }: { sub: SubView; name: string; limits: Limits | null; group: string | undefined; held: Held | null; now: number }) {
  if (untold(limits, name)) return held ? <HeldCell group={group} held={held} now={now} /> : null;
  if (group === undefined) return <LimitLine sub={sub} name={name} limits={limits} now={now} held={held} />;
  return <GroupLine sub={sub} name={name} limits={limits!} now={now} group={group} held={held} />;
}

export function LimitCell({ sub, name, now }: { sub: SubView; name: string; now: number }) {
  const t = useT();
  if (sub.kind === 'api_key') return <span className="cell-na">{t.subs.noPlanLimits}</span>;
  const { group } = limitState(sub, now);
  const limits = group ? groupLimits(group) : sub.limits;
  return <WindowCell sub={sub} name={name} limits={limits} group={group?.name} held={heldIn(sub, name, limits, now)} now={now} />;
}

/* Whether a machine on this account is on the line. */
const quotaOnline = (sub: SubView, quota: PlanQuota) => sub.machines.some(m => m.online && quota.machineIds.includes(m.id));

/* The machines on an account, by name. */
function QuotaMachines({ sub, quota }: { sub: SubView; quota: PlanQuota }) {
  return <bdi>{sub.machines.filter(m => quota.machineIds.includes(m.id)).map(m => m.hostname).join(', ')}</bdi>;
}

/* How old an account's reading is: always while none of its machines is on the line, as the last one they gave; else where
   it is old or a window started over since, which no reading has confirmed. */
function QuotaAge({ sub, quota, shares, now }: { sub: SubView; quota: PlanQuota & { limitsUpdatedAt: string }; shares: ReturnType<typeof knownShares>; now: number }) {
  const t = useT();
  const at = quota.limitsUpdatedAt;
  if (!quotaOnline(sub, quota)) return <bdi><Phrase words={t.subs.quotas.offline} values={[<Age at={at} now={now} />]} /></bdi>;
  return [null, ...shares.map(share => share.at)].some(reset => readBefore(quota, reset, now)) ? <Age at={at} now={now} /> : null;
}

/* An account's last reading in one line: the share of each main window, how old it is where that matters, and while it holds
   turns back, until when, a check of Hornhoof's apart from a reset of the provider's. Unknown before its first reading. */
function QuotaLine({ sub, quota, now }: { sub: SubView; quota: PlanQuota; now: number }) {
  const t = useT();
  const { language } = useLanguage();
  if (!quota.limitsUpdatedAt) return <span className="cell-na">{t.subs.quotas.unknown}</span>;
  const state = limitState(quota, now);
  const shares = knownShares(state.group ? groupLimits(state.group) : quota.limits);
  const held = state.reached ? holdingWords(t, language, { ...state, probeAt: probeOf(quota.limits, state) }, now) : null;
  return (
    <span className="pl-line">
      <ShareWords shares={shares} />
      <QuotaAge sub={sub} quota={{ ...quota, limitsUpdatedAt: quota.limitsUpdatedAt }} shares={shares} now={now} />
      {held && <span className="full"><LimitSaid said={held} /></span>}
    </span>
  );
}

/* An account's line, and that its quota is its machine's alone where its provider did not confirm the account. */
function QuotaValue({ sub, quota, now }: { sub: SubView; quota: PlanQuota; now: number }) {
  const t = useT();
  return <><QuotaLine sub={sub} quota={quota} now={now} />{!quota.confirmed && <p className="cb-note">{t.subs.quotas.unconfirmed}</p>}</>;
}

/* The quota of each account the plan's machines run on, for a plan whose provider counts it by account (#2149): the machines
   on it and its last reading. Nothing for any other plan. */
export function AccountQuotas({ sub, now }: { sub: SubView; now: number }) {
  const t = useT();
  const quotas = sub.quotas ?? [];
  if (!quotas.length) return null;
  return (
    <Block wide title={t.subs.quotas.title}>
      <Rows rows={quotas.map((quota): Row => [quota.machineIds.join(' '), <QuotaMachines sub={sub} quota={quota} />, <QuotaValue sub={sub} quota={quota} now={now} />])} />
    </Block>
  );
}
