import { Button, CutFrame, Portrait as Face, dashedFrame } from "#controls";
import { rowStatus, displayName, displayProvider, signsIn } from "./catalog";
import { avatarFor } from "./avatars";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { dropHire } from "./hiring";
import { useCopy, useLocale } from "#locale";
import { unavailable } from "./connectionFlow";
import { profileCopy } from "./profileCopy";
import { createContext, useContext, useState, type HTMLAttributes, type ReactNode } from "react";
import type { CrewPanelProps, Connection, Directory, HireRequest, Machine, Member, UsageLimits } from "@contract";
import {
  ArrowDown,
  ArrowUp,
  GripVertical,
  Settings2,
  Bot,
  ChevronRight,
  Layers3,
  Monitor,
  Server,
} from "lucide-react";
import {
  agentsOnMachine,
  assignedTo,
  isExcluded,
  rosterMembers,
  connectionFor,
  machineFor,
  machinesFor,
  ownerName,
  providerSubtitle,
  subscriptionsFor,
  usedPercent,
  type Item,
  type Tab,
} from "./directory";
import css from "./roster.module.css";
import { ordered, press, type Order } from "./subscriptionOrder";
import { freshest, shownRows, standsFor, weekOnly, type Entry } from "./entries";
import { Flow, type Line } from "./Flow";
import { localPhoto } from "./profile";
import { ProviderMark } from "./ProviderMark";
import { MachineCapacity, MachineSpec } from "./MachineCapacity";
import { useTransfers, type Transfers } from "./Transfers";
import { isOwn, mayChange, standsOn } from "./connectionFlow";
import { spelled } from "./profiles";
import { AddComputer, type AddTo } from "./AddComputer";
import type { ComputerMove } from "./computerMove";
import { capOf, capState, measured, primaryGroup } from "./cap";
import { CapNote, capText, ReserveMark, type Threshold } from "./CapControl";
import capCss from "./cap.module.css";

export const Profiles = createContext<NonNullable<CrewPanelProps["profiles"]>>({});

/** F45: the host's name of a limit window (`CrewPanelProps.periodLabel`); none: the crew's own caption. */
export const PeriodLabel = createContext<CrewPanelProps["periodLabel"]>(undefined);
export function Portrait({
  member,
  ignoreFallback = false,
}: {
  member: Member;
  ignoreFallback?: boolean;
}) {
  const profile = useContext(Profiles)[member.id];
  const custom = localPhoto(member.photo);
  const avatar = member.kind === "agent" && !custom ? avatarFor(member.avatar) : undefined;
  const image =
    custom ??
    (member.kind === "agent"
      ? (avatar?.image ?? (ignoreFallback ? undefined : profile?.image))
      : undefined);
  const position = custom ? undefined : (avatar?.position ?? profile?.position);
  return (
    <Face name={member.name} image={image} position={position} sheet={member.avatar === undefined ? "300%" : "500%"} className={css.photo}>
      {member.kind === "agent" ? <Bot /> : undefined}
    </Face>
  );
}

/** A limit bar with the project's threshold on it: a mark, or the handle that drags it. */
function Gauge({ threshold, period, children }: { threshold?: Threshold; period?: string; children: ReactNode }) {
  const words = useCrewCopy();
  if (!threshold) return children;
  const { value, handle, open } = threshold;
  const left = value + "%";
  return (
    <span className={capCss.gauge} data-handle={handle ? true : undefined} data-open={open ? true : undefined} onClick={open}>
      {children}
      {value < 100 && (
        <span className={capCss.beyond} style={{ left }} aria-hidden={handle ? true : undefined}>
          <CutFrame className={capCss.badge} role="img" aria-label={capText(value, words)}>
            {value}%
          </CutFrame>
        </span>
      )}
      {value < 100 && !handle && <i className={capCss.mark} style={{ left }} aria-hidden="true" />}
      {handle?.(period)}
    </span>
  );
}

function Meter({ label, pct, reset, threshold }: { label: string; pct: number; reset?: string; threshold?: Threshold }) {
  const words = useCrewCopy();
  const remaining = `${100 - pct}% ${words.left}`;
  const resetAt = reset?.trim();
  const resetText = resetAt ? `${words.resets} ${resetAt}` : undefined;
  return (
    <span
      className={css.meter}
      data-level={pct === 100 ? "exhausted" : pct >= 80 ? "warning" : "normal"}
    >
      <span>
        <span className={css.period}>{label}</span>
        <b>{pct}%</b>
      </span>
      <Gauge threshold={threshold} period={label}>
        <span
          className={css.track}
          role="meter"
          aria-label={words.usagePeriod + " " + label}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
          aria-valuetext={resetText ? `${pct}% · ${remaining} · ${resetText}` : `${pct}% · ${remaining}`}
        >
          <span style={{ width: pct + "%" }} />
        </span>
      </Gauge>
      <span className={css.meterMeta}>
        <span className={css.remaining}>{remaining}</span>
        {resetText && (
          <span className={css.reset}>{resetText}</span>
        )}
      </span>
    </span>
  );
}

/** What the request for the limits is doing. `known`: figures from an earlier answer stay beside it. */
type LimitsStatusProps = {
  state: NonNullable<Connection["limitsState"]>;
  known: boolean;
  bare?: boolean;
  signIn?: () => void;
};
function LimitsStatus({ state, known, bare, signIn }: LimitsStatusProps) {
  const words = useCrewCopy();
  // Figures on the card outweigh a read that failed after them.
  if (state === "error") return known ? null : <span className={css.reset} role="status">{words.limitsFailed}</span>;
  if (state === "signed-out")
    return (
      <span className={css.reset} role="status">
        {signIn ? <Button onClick={signIn}>{words.signInAgain}</Button> : words.limitsSignedOut}
      </span>
    );
  if (state === "waiting") return <span className={css.reset} role="status">{words.limitsWaiting}</span>;
  if (known) return <span className={css.updating} role="status">{words.limitsUpdating}</span>;
  return (
    <span className={css.loading} role="status">
      {!bare && <span className={css.track} aria-hidden="true" />}
      {words.limitsLoading}
    </span>
  );
}

/** No figures to draw on: the threshold can still be set. */
function EmptyGauge({ threshold }: { threshold: Threshold }) {
  return (
    <Gauge threshold={threshold}>
      <span className={css.track} aria-hidden="true" />
    </Gauge>
  );
}

type WindowsProps = {
  limits: UsageLimits;
  caption?: string;
  state?: Connection["limitsState"];
  threshold?: Threshold;
  note?: ReactNode;
  signIn?: () => void;
};
function Windows({ limits, caption, state, threshold, note, signIn }: WindowsProps) {
  const words = useCrewCopy();
  const { language } = useLocale();
  const { window, week, windowReset, weekReset, windowMinutes, weekMinutes } = limits;
  const periodLabel = useContext(PeriodLabel);
  const shortName = windowMinutes && periodLabel ? periodLabel(windowMinutes, language) : words.hours;
  const longName = weekMinutes && periodLabel ? periodLabel(weekMinutes, language) : words.days;
  const short = usedPercent(window);
  const long = usedPercent(week);
  // The counted figure stands on its own only where no window can be drawn.
  const counted = short === undefined && long === undefined ? usedPercent(limits.used) : undefined;
  const known = short !== undefined || long !== undefined || counted !== undefined;
  return (
    <span
      className={css.quota}
      data-caption={known ? caption : undefined}
      data-both={short !== undefined && long !== undefined}
    >
      {!known && !state && <span className={css.reset}>{words.limitsUnknown}</span>}
      {short !== undefined && <Meter label={shortName} pct={short} reset={windowReset} threshold={threshold} />}
      {long !== undefined && <Meter label={longName} pct={long} reset={weekReset} threshold={threshold} />}
      {counted !== undefined && <Meter label={words.periodUnknown} pct={counted} threshold={threshold} />}
      {!known && threshold && <EmptyGauge threshold={threshold} />}
      {state && <LimitsStatus state={state} known={known} bare={!!threshold} signIn={signIn} />}
      {note}
    </span>
  );
}

type LimitsProps = {
  subscription: Connection;
  summary?: boolean;
  threshold?: Threshold;
  note?: ReactNode;
  signIn?: () => void;
  /** A press on the still mark's gauge, where the threshold cannot be dragged. */
  open?: () => void;
};
export function Limits({ subscription, summary = false, threshold, note, signIn, open }: LimitsProps) {
  const words = useCrewCopy();
  const limits = subscription.limits ?? {};
  const groups = (limits.groups ?? []).filter(measured);
  const state = subscription.limitsState;
  const cap = capOf(subscription);
  const shown = threshold ?? (cap < 100 ? { value: cap, open } : undefined);
  if (!groups.length)
    return (
      <Windows limits={limits} caption={words.used} state={state} threshold={shown} note={note} signIn={signIn} />
    );
  // Keep the primary group's own windows together.
  const primary = primaryGroup(subscription, groups);
  // The primary group may have no window to draw while the server still counts it.
  const unseen = primary ? undefined : limits.used;
  if (summary && !primary)
    return <Windows limits={{ used: unseen }} state={state} threshold={shown} note={note} />;
  const visible = summary && primary ? [primary] : groups;
  return (
    <span className={css.groups}>
      {visible.map((g, i) => (
        <span className={css.group} key={i}>
          <small title={g.name}>{g.name}</small>
          <Windows limits={g} threshold={g === primary ? shown : undefined} />
        </span>
      ))}
      {unseen !== undefined && <Windows limits={{ used: unseen }} threshold={shown} />}
      {!primary && unseen === undefined && shown && <EmptyGauge threshold={shown} />}
      {state && <LimitsStatus state={state} known signIn={signIn} />}
      {note}
    </span>
  );
}

/** What stands on the card of somebody waiting to be hired, and whether nothing will come of it. */
export function useHireState(data: Directory, hire?: HireRequest) {
  const words = useCrewCopy();
  const reasons = useCopy(profileCopy);
  const stopped = unavailable(data, hire?.person);
  // The first officer is asked only for the sign-in the hire was ordered on: once that is gone, nothing is chosen.
  const unfit =
    !!hire &&
    (hire.unfit ||
      !data.subscriptions.some(
        (s) => s.id === hire.person.subscriptionId && s.profileId === hire.profileId && s.machineId === hire.person.machineId,
      ));
  const text = stopped ? reasons[stopped.reason].replace("{name}", stopped.name) : unfit ? words.unfit : words.selecting;
  return { unfit, turning: !unfit && !stopped, text };
}

type Listing<T extends Item> = {
  data: Directory;
  item: T;
  go: (item: Item) => void;
};
function MemberCard({ data, item, go, moves, selected, drop }: Listing<Member> & {
  moves?: Transfers; selected?: boolean; drop?: (next: Directory) => void;
}) {
  const words = useCrewCopy();
  const profile = useContext(Profiles)[item.id];
  const isAgent = item.kind === "agent";
  const hire = isAgent ? data.hiring?.find(({ person }) => person.id === item.id) : undefined;
  const { unfit, turning, text } = useHireState(data, hire);
  if (hire) {
    return (
      <CutFrame as="div" className={css.member} data-agent="true" data-pending="true">
        <Portrait member={item} />
        <div className={css.bio}>
          <span className={css.name}><strong>{item.name}</strong></span>
          <span className={css.role}>{item.role || words.agent}</span>
          <span className={css.approval} role="status" data-unfit={!turning || undefined}>{text}</span>
          {unfit && drop && (
            <Button variant="ghost" className={css.drop} onClick={() => drop(dropHire(data, hire.id))}>{words.drop}</Button>
          )}
        </div>
      </CutFrame>
    );
  }
  const task = profile?.task;
  return (
    <CutFrame as="div" className={css.member} data-agent={isAgent} data-moving={!!moves} aria-current={selected || undefined} {...moves?.handle(item)}>
      <Portrait member={item} />
      <button type="button" className={css.bio} onClick={() => go(item)}>
        <span className={css.name}>
          <strong>{item.name}</strong>
          {!moves && <ChevronRight />}
        </span>
        <span className={css.role}>{item.role || (isAgent ? words.agent : words.member)}</span>
        <ReserveMark data={data} member={item} />
        {task && (
          <span className={css.task} title={task}>
            {task}
          </span>
        )}
      </button>
      {moves && (
        <button type="button" className={css.grip} {...moves.grip(item)}>
          <GripVertical />
        </button>
      )}
    </CutFrame>
  );
}

function Chips({ data, people, moves }: { data: Directory; people: Member[]; moves?: Transfers }) {
  const words = useCrewCopy();
  return (
    <div className={css.chips}>
      {people.map((person) => (
        <CutFrame as="span" className={css.chip} key={person.id} {...moves?.handle(person)}>
          {moves && <GripVertical />}
          <Portrait member={person} />
          {moves ? (
            <button type="button" className={css.chipName} {...moves.grip(person)}>
              <strong>{person.name}</strong>
              <ReserveMark data={data} member={person} />
            </button>
          ) : (
            <span className={css.chipName}>
              <strong>{person.name}</strong>
              <ReserveMark data={data} member={person} />
            </span>
          )}
        </CutFrame>
      ))}
      {!people.length && <span className={css.dim}>{words.emptyAssignment}</span>}
    </div>
  );
}

/** The words of a line that may be cut, whole on hover. */
const textOf = (node: ReactNode) => (typeof node === "string" ? node : undefined);

/** F100: the row of a subscription and of a computer: what it is, how it is, what runs together with it and the
 * agents of that, listed under the row by a press on their badge. `children` is the rest of the row. */
function Row({
  data, moves, target, row, icon, title, subtitle, onTitle, status, lines, opened, toggle, after, children,
}: {
  data: Directory;
  moves?: Transfers;
  target: string;
  /** The records the row stands for, when it stands for several. */
  row?: readonly string[];
  icon: ReactNode;
  title: string;
  subtitle: ReactNode;
  onTitle?: () => void;
  status: { text: string; ok: boolean; warn?: boolean };
  lines: Line[];
  opened: boolean;
  toggle: () => void;
  after?: ReactNode;
  children: ReactNode;
}) {
  const words = useCrewCopy();
  const name = (
    <span className={css.identifier}>
      {icon}
      <span>
        <strong title={textOf(title)}>{title}</strong>
        {subtitle && <small title={textOf(subtitle)}>{subtitle}</small>}
      </span>
    </span>
  );
  return (
    <CutFrame as="article" className={css.account} {...moves?.target(target, row)}>
      <div className={css.record}>
        {onTitle ? <button type="button" className={css.openMachine} onClick={onTitle}>{name}</button> : name}
        <span className={css.state} data-on={status.ok} data-warn={status.warn}>
          {status.text}
        </span>
        {lines.length ? (
          <Flow label={title} lines={lines} opened={opened} toggle={toggle} after={after} />
        ) : (
          <span className={css.dim}>{words.noSubscriptions}</span>
        )}
        {children}
      </div>
      {opened && (
        <div className={css.staff}>
          {lines.filter((line) => line.people.length).map((line) => (
            <div key={line.id} {...line.props}>
              <span className={css.place}>
                {line.icon}
                {line.name}
              </span>
              <Chips data={data} people={line.people} moves={moves} />
            </div>
          ))}
        </div>
      )}
    </CutFrame>
  );
}

export function ConnectionRow({
  data,
  entry,
  go,
  moves,
  locked,
  onSignIn,
  onAdd,
  opened,
  toggle,
  viewer,
}: Pick<Listing<Connection>, "data" | "go"> & {
  viewer?: string;
  /** F100: connects the subscription to one more computer; nothing where it cannot be done. */
  onAdd?: AddTo;
  entry: Entry;
  moves: Transfers;
  locked: boolean;
  onSignIn?: CrewPanelProps["onSignIn"];
  opened: boolean;
  toggle: () => void;
}) {
  const words = useCrewCopy();
  const { records } = entry;
  const item = standsFor(entry);
  const status = rowStatus(records, words);
  const again = onSignIn && !locked && signsIn(item);
  const lines = records.map((record) => {
    const pc = machinesFor(data, record)[0];
    return {
      id: record.id,
      icon: <Monitor />,
      name: pc?.name ?? words.noMachine,
      people: assignedTo(data, record.id),
      open: records.length > 1 ? () => go(record) : undefined,
      props: { title: pc && (pc.online ? words.online : words.offline), ...moves.target(record.id) },
    };
  });
  return (
    <Row
      data={data}
      moves={moves}
      target={item.id}
      row={records.map((s) => s.id)}
      icon={<ProviderMark provider={item.provider} />}
      title={displayName(item)}
      subtitle={providerSubtitle(item, words.localModel)}
      status={status}
      lines={lines}
      opened={opened}
      toggle={toggle}
      after={onAdd && <AddComputer data={data} entry={entry} item={item} add={onAdd} viewer={viewer} />}
    >
      <Limits
        subscription={item}
        summary
        signIn={again ? () => onSignIn(item) : undefined}
        open={() => go(item)}
        note={<CapNote data={data} subscription={records.find((s) => capState(data, s)) ?? item} />}
      />
      <Button variant="ghost" className={css.settings} aria-label={words.configure} title={words.configure} onClick={() => go(item)}>
        <Settings2 />
      </Button>
    </Row>
  );
}

export function MachineRow({
  data,
  item,
  go,
  machineResources,
  moves,
  moving,
  opened,
  toggle,
}: Listing<Machine> &
  Pick<CrewPanelProps, "machineResources"> &
  { moves?: Transfers; moving: ComputerMove["moving"]; opened: boolean; toggle: () => void }) {
  const words = useCrewCopy();
  const resources = machineResources?.[item.id];
  const people = agentsOnMachine(data, item.id);
  const lines: Line[] = subscriptionsFor(data, item).map((s) => {
    const theirs = item.ownerId && s.ownerId !== item.ownerId && ownerName(data, s, "");
    return {
      id: s.id,
      icon: <ProviderMark provider={s.provider} />,
      name: theirs ? `${displayName(s)} · ${theirs}` : displayName(s),
      people: people.filter((m) => m.subscriptionId === s.id),
    };
  });
  const others = people.filter((m) => !lines.some((line) => line.id === m.subscriptionId));
  if (others.length) lines.push({ id: "", icon: <Layers3 />, name: words.noSubscription, people: others });
  return (
    <Row
      data={data}
      moves={moves}
      target={item.id}
      icon={<span className={css.badge}><Server /></span>}
      title={item.name}
      subtitle={<MachineSpec resources={resources} fallback={item.platform} />}
      onTitle={() => go(item)}
      status={{ text: item.online ? words.online : words.offline, ok: item.online }}
      lines={lines}
      opened={opened}
      toggle={toggle}
    >
      {resources && <div className={css.resources}><MachineCapacity resources={resources} /></div>}
      <ChevronRight className={css.arrow} />
      {people.some((person) => moving[person.id]) && (
        <span className={css.moves}>
          {people.map((person) => {
            const move = moving[person.id];
            if (!move) return null;
            const to = data.machines.find((m) => m.id === move.to)?.name ?? move.to;
            return (
              <small key={person.id} role="status">
                {person.name} · {(move.waiting ? words.moveWaits : words.moving).replace("{name}", to)}
              </small>
            );
          })}
        </span>
      )}
    </Row>
  );
}

export const groupings = (words: CrewWords) => ({
  members: { owner: words.byOwner, department: words.byDepartment },
  subscriptions: { all: words.allSubscriptions, owner: words.byOwner, provider: words.byProvider },
  machines: { all: words.allMachines, online: words.byStatus, platform: words.byPlatform },
});
type RosterProps = {
  viewer?: string;
  machineResources?: CrewPanelProps["machineResources"];
  confirmed: readonly Connection[];
  data: Directory;
  tab: Tab;
  groupBy: string;
  locked: boolean;
  departments: string[];
  change: (next: Directory, message: string) => void;
  say?: (message: string) => void;
  items: Item[];
  go: (item: Item) => void;
  onSignIn?: CrewPanelProps["onSignIn"];
  onAdd?: AddTo;
  selected?: string; // the member whose card is open beside the list
  computers?: ComputerMove;
  /** How the subscriptions are sorted: the panel keeps it while a card is open. */
  order?: Order;
  sort?: (order: Order) => void;
};
export default function Roster({
  data,
  machineResources,
  tab,
  groupBy,
  items,
  go,
  locked,
  change,
  say,
  departments,
  confirmed, selected,
  onSignIn,
  onAdd,
  computers,
  viewer,
  order,
  sort,
}: RosterProps) {
  const words = useCrewCopy();
  // Who is not the captain changes their own subscriptions only.
  const closed = locked || !mayChange(data, viewer);
  const { language } = useLocale();
  const [opened, open] = useState("");
  // Every title that sorts wears its arrow, pointing where the next press would open it; faint until it sorts.
  const column = (key: Order["key"], label: ReactNode) => {
    const active = order?.key === key;
    const Arrow = (active ? order.down : press(undefined, key).down) ? ArrowDown : ArrowUp;
    return (
      <button type="button" className={css.sort} aria-pressed={active} onClick={() => sort?.(press(order, key))}>
        {label}
        <Arrow aria-hidden />
      </button>
    );
  };
  const profiles = useContext(Profiles);
  const groups = new Map<string, Item[]>();
  const byDepartment = tab === "members" && groupBy === "department";
  const department = (member: Member) =>
    spelled(member.department ?? profiles[member.id]?.department ?? "", departments);
  const members = rosterMembers(data);
  const searching = items.length !== members.length;
  const departmentList = [...new Set([...departments, ...members.map(department), ""])];
  const may = (person: Member) => mayChange(data, viewer, connectionFor(data, person)?.ownerId);
  const moves = useTransfers({
    field: byDepartment ? "department" : "subscriptionId",
    data,
    change,
    say,
    // Who is not the captain carries the agents of their own subscriptions between those alone.
    locked: tab === "subscriptions" ? locked : closed,
    may,
    fits: (_, id) => !id || mayChange(data, viewer, data.subscriptions.find((s) => s.id === id)?.ownerId),
    source: byDepartment ? department : (m) => m.subscriptionId ?? "",
    targets: byDepartment
      ? departmentList.map((id) => ({ id, title: id || words.noDepartment }))
      : [
          ...data.subscriptions.map((s) => ({
            id: s.id,
            title: displayName(s),
            detail: [
              providerSubtitle(s, words.localModel),
              ownerName(data, s, words.noOwner),
              ...machinesFor(data, s).map((m) => m.name),
            ]
              .filter(Boolean)
              .join(" · "),
            disabled: !confirmed.some((c) => c.id === s.id),
          })),
          { id: "", title: tab === "members" ? words.unassigned : words.noSubscription },
        ],
  });
  // F98: the same drag, between computers.
  const carrying = useTransfers({
    field: "subscriptionId",
    data,
    change,
    say,
    locked,
    source: (m) => machineFor(data, m)?.id ?? "",
    targets: data.machines.map((m) => ({ id: m.id, title: m.name, disabled: !m.online })),
    fits: (person, id) => {
      const sub = connectionFor(data, person);
      return !sub || standsOn(data, sub.ownerId, id);
    },
    may,
    carry: (person, id) => void computers?.carry(person, id),
  });
  const unassigned =
    tab === "subscriptions" && items.length === data.subscriptions.length && items.length
      ? data.members.filter((m) => m.kind === "agent" && !isExcluded(m) && !connectionFor(data, m))
      : [];
  function group(item: Item) {
    if ("kind" in item) {
      return department(item);
    }
    if ("provider" in item) {
      if (groupBy === "provider") return displayProvider(item.provider, words.localModel);
    }
    if ("online" in item) {
      if (groupBy === "online") return item.online ? words.online : words.offline;
      if (groupBy === "platform") return item.platform;
    }
    return "";
  }
  // F100: one row for the records of one subscription.
  const rows = tab !== "subscriptions" ? [] : shownRows(data, items);
  const listed = tab === "subscriptions" ? rows.map(({ records }) => records[0]) : items;
  for (const item of listed) {
    const title = group(item);
    const section = groups.get(title) ?? [];
    section.push(item);
    groups.set(title, section);
  }
  // Keep a vacated department as a destination even when its last member moved.
  const initialDepartments = new Set(departments.map((dept) => dept.trim()));
  if (byDepartment && !searching && items.length) {
    for (const dept of departmentList)
      if (!groups.has(dept) && (initialDepartments.has(dept) || moves.target(dept)["data-target"]))
        groups.set(dept, []);
  }
  const sections = [...groups];
  /** The rows of a section, sorted as the titles say: by the figures or the computer the row shows. */
  function sorted(records: Connection[]) {
    const mine = rows.filter((row) => records.includes(row.records[0]));
    if (!order) return mine;
    const shown = mine.map((row) => (order.key === "limit" ? freshest(row) : row.records[0]));
    return ordered(data, shown, order, language).map((s) => mine[shown.indexOf(s)]!);
  }
  if (byDepartment) sections.sort(([a], [b]) => departmentList.indexOf(a) - departmentList.indexOf(b));
  if (tab === "members" && !byDepartment) {
    return (
      <div className={css.roster} data-list="members" data-group="owner">
        <Tree {...{ data, items, moves, go, selected, searching, change }} locked={closed} />
        {moves.chooser}
      </div>
    );
  }
  const showResources = tab === "machines" && items.some((item) => machineResources?.[item.id]);
  // F100: the column's title names the seven days only when no row draws another window; then no row repeats it.
  const week = tab === "subscriptions" && rows.every((row) => {
    const { limits } = freshest(row);
    return !limits || weekOnly(limits);
  });
  return (
    <div className={css.roster} data-list={tab} data-group={groupBy} data-resources={showResources || undefined} data-week={week || undefined}>
      {tab !== "members" && items.length > 0 && (
        <div className={css.heading}>
          {tab === "subscriptions" ? column("name", words.subscription) : <span>{words.machine}</span>}
          <span>{words.status}</span>
          {tab === "subscriptions" ? column("machine", words.machines) : <span>{words.subscriptionsStaff}</span>}
          {showResources && <span>{words.resources}</span>}
          {tab === "subscriptions" &&
            column("limit", week
              ? <><span className={css.full}>{words.usedWeek}</span><span className={css.short}>{words.usedWeekShort}</span></>
              : words.used)}
        </div>
      )}
      {sections.map(([title, records]) => (
        <section key={title} {...(byDepartment ? moves.target(title) : undefined)}>
          {(title || byDepartment) && (
            <h4 className={css.title}>
              {title || words.noDepartment}
              <span>{records.length}</span>
            </h4>
          )}
          <div className={css.records}>
            {tab === "subscriptions" ? (
              <Owned quiet data={data} go={go} rows={sorted(records as Connection[])} owner={(row) => row.records[0].ownerId}>
                {(row) => (
                  <ConnectionRow
                    entry={row}
                    data={data}
                    go={go}
                    moves={moves} onAdd={onAdd} viewer={viewer}
                    onSignIn={isOwn(data, viewer, row.records[0].ownerId) ? onSignIn : undefined}
                    locked={locked || !mayChange(data, viewer, row.records[0].ownerId)}
                    opened={opened === row.id}
                    toggle={() => open(opened === row.id ? "" : row.id)}
                  />
                )}
              </Owned>
            ) : tab === "machines" ? (
              <Owned quiet data={data} go={go} rows={records as Machine[]} owner={(row) => row.ownerId}>
                {(item) => (
                  <MachineRow
                    {...{ item, data, go, machineResources }}
                    // Without the ship's own address a sign-in cannot be moved, so nothing offers it.
                    moves={computers ? carrying : undefined}
                    moving={computers?.moving ?? {}}
                    opened={opened === item.id}
                    toggle={() => open(opened === item.id ? "" : item.id)}
                  />
                )}
              </Owned>
            ) : (records as Member[]).map((item) => (
              <MemberCard
                data={data}
                moves={byDepartment && !closed && item.kind === "agent" ? moves : undefined}
                key={item.id} selected={item.id === selected}
                item={item}
                go={go}
                drop={closed ? undefined : (next) => change(next, words.saved)}
              />
            ))}
            {!records.length && <p className={css.vacant + " " + dashedFrame}>{words.noMembers}</p>}
          </div>
        </section>
      ))}
      {unassigned.length > 0 && (
        <section className={css.unassigned} {...moves.target("")}>
          <h4 className={css.title}>
            {words.noSubscription}
            <span>{unassigned.length}</span>
          </h4>
          <Chips data={data} people={unassigned} moves={moves} />
        </section>
      )}
      {moves.chooser}
      {carrying.chooser}
    </div>
  );
}

/** The tree of the crew: an owner's line and a branch line to each row under it, the same on every tab. `quiet` is
 * the smaller sign, where the list is not about people; `target` makes a branch a drop target. */
function Owned<T extends { id: string }>({ data, go, rows, owner: ownerOf, quiet, listed, target, children }: {
  data: Directory;
  go: (item: Item) => void;
  rows: T[];
  owner: (row: T) => string | undefined;
  quiet?: boolean;
  /** An owner shown though nothing stands under them. */
  listed?: (owner: Member) => boolean;
  target?: (row: T) => HTMLAttributes<HTMLElement>;
  children: (row: T) => ReactNode;
}) {
  const words = useCrewCopy();
  const owners = data.members.filter((m) => m.kind === "human");
  const of = (row: T) => owners.find((m) => m.id === ownerOf(row));
  const Branch = target ? "article" : "div";
  return (
    <>
      {[...owners, undefined].map((owner) => {
        const theirs = rows.filter((row) => of(row) === owner);
        if (!theirs.length && !(owner && listed?.(owner))) return null;
        return (
          <div className={css.root} key={owner?.id ?? ""}>
            {owner ? (
              <button type="button" className={css.ownerNode} data-quiet={quiet} onClick={() => go(owner)}>
                <Portrait member={owner} />
                <strong>{owner.name}</strong>
                <span>{owner.role}</span>
                <ChevronRight />
              </button>
            ) : (
              <h4>{words.noOwner}</h4>
            )}
            {theirs.map((row) => (
              <Branch className={css.branch} key={row.id} {...target?.(row)}>{children(row)}</Branch>
            ))}
          </div>
        );
      })}
    </>
  );
}

function Tree({
  data,
  items,
  go,
  moves,
  locked,
  selected,
  searching,
  change,
}: Pick<RosterProps, "data" | "items" | "go" | "locked" | "selected" | "change"> & { moves: Transfers; searching: boolean }) {
  const words = useCrewCopy();
  const people = items.filter((i): i is Member => "kind" in i);
  const owners = data.members.filter((m) => m.kind === "human");
  const agents = people.filter((m) => m.kind === "agent");
  const links = (s: Connection) => agents.filter((m) => m.subscriptionId === s.id);
  const idle = agents.filter((m) => !connectionFor(data, m));
  const rows = (members: Member[]) =>
    members.length ? (
      <div className={css.records}>
        {members.map((member) => (
          <MemberCard
            data={data}
            key={member.id}
            go={go}
            item={member}
            drop={locked ? undefined : (next) => change(next, words.saved)}
            moves={locked ? undefined : moves}
            selected={member.id === selected}
          />
        ))}
      </div>
    ) : (
      <p className={css.vacant}>{words.emptyAssignment}</p>
    );
  const listed = (owner: Member) => people.some((m) => m.id === owner.id);
  // A search keeps the subscriptions of an owner it found, and those of the agents it found.
  const shown = data.subscriptions.filter((s) => {
    const owner = owners.find((m) => m.id === s.ownerId);
    return links(s).length > 0 || (owner ? listed(owner) : !searching);
  });
  const unassignTarget = moves.target("");
  return (
    <>
      <Owned data={data} go={go} rows={shown} owner={(sub) => sub.ownerId} listed={listed} target={(sub) => moves.target(sub.id)}>
        {(sub) => {
          const devices = machinesFor(data, sub);
          return (
            <>
              <button type="button" className={css.node} onClick={() => go(sub)}>
                <span className={css.sourceMark}><ProviderMark provider={sub.provider} /></span>
                <strong>{displayName(sub)}</strong>
                {providerSubtitle(sub, words.localModel) && <span>{providerSubtitle(sub, words.localModel)}</span>}
                {!sub.enabled && <span className={css.disabled}>{words.disabled}</span>}
                {devices.length > 0 && (
                  <span className={css.devices}>
                    <Monitor />
                    {devices.map((d) => d.name).join(", ")}
                  </span>
                )}
                <ChevronRight />
              </button>
              {rows(links(sub))}
            </>
          );
        }}
      </Owned>
      {(idle.length > 0 || !!unassignTarget["data-target"]) && (
        <article className={css.idle} {...unassignTarget}>
          <h4 className={css.title}>
            {words.unassigned}
            <span>{idle.length}</span>
          </h4>
          {idle.length ? rows(idle) : null}
        </article>
      )}
    </>
  );
}
