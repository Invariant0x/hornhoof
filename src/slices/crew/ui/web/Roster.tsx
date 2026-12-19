import { Button, CutFrame } from "#controls";
import { displayName, displayProvider } from "./catalog";
import { avatarFor } from "./avatars";
import { operational } from "./connectionFlow";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { createContext, useContext } from "react";
import type { CrewPanelProps, Connection, Directory, Machine, Member, UsageLimits } from "@contract";
import {
  GripVertical,
  Settings2,
  MessageSquare,
  Bot,
  ChevronRight,
  Layers3,
  Monitor,
  Server,
  UserRound,
} from "lucide-react";
import {
  assignedTo,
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
import { localPhoto } from "./profile";
import { ProviderMark } from "./ProviderMark";
import { useTransfers, type Transfers } from "./Transfers";

export const Profiles = createContext<NonNullable<CrewPanelProps["profiles"]>>({});

export const Chat = createContext<CrewPanelProps["onTalk"]>(undefined);
export function Portrait({
  member,
  interactive = false,
  ignoreFallback = false,
}: {
  member: Member;
  interactive?: boolean;
  ignoreFallback?: boolean;
}) {
  const words = useCrewCopy();
  const profile = useContext(Profiles)[member.id];
  const talk = useContext(Chat);
  const custom = localPhoto(member.photo);
  const avatar = member.kind === "agent" && !custom ? avatarFor(member.avatar) : undefined;
  const image =
    custom ??
    (member.kind === "agent"
      ? (avatar?.image ?? (ignoreFallback ? undefined : profile?.image))
      : undefined);
  const position = custom ? undefined : (avatar?.position ?? profile?.position);
  const initials = member.name
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((s) => s[0])
    .join("")
    .toLocaleUpperCase("ru");
  const face = (
    <span
      className={css.photo}
      aria-hidden
      style={
        image
          ? {
              backgroundImage: "url(" + JSON.stringify(image) + ")",
              backgroundSize: position
                ? member.avatar !== undefined
                  ? "500% 500%"
                  : "300% 300%"
                : "cover",
              backgroundPosition: position ?? "50% 50%",
            }
          : undefined
      }
    >
      {!image && (member.kind === "agent" ? <Bot /> : initials || <UserRound />)}
    </span>
  );
  if (!interactive || !talk || member.kind !== "agent" || profile?.status === "Покинул экипаж")
    return face;
  return (
    <button
      type="button"
      className={css.quickChat}
      title={words.openChat + " · " + member.name}
      aria-label={words.chat + " · " + member.name}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        talk(member.id);
      }}
    >
      {face}
      <i>
        <MessageSquare aria-hidden />
      </i>
    </button>
  );
}

function Meter({ label, pct, reset }: { label: string; pct: number; reset?: string }) {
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
        {label}
        <b>{pct}%</b>
      </span>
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
      <span className={css.meterMeta}>
        <span className={css.remaining}>{remaining}</span>
        {resetText && (
          <span className={css.reset}>{resetText}</span>
        )}
      </span>
    </span>
  );
}

function Windows({ limits, caption }: { limits: UsageLimits; caption?: string }) {
  const words = useCrewCopy();
  const { window, week, windowReset, weekReset } = limits;
  const short = usedPercent(window);
  const long = usedPercent(week);
  const known = short !== undefined || long !== undefined;
  return (
    <span
      className={css.quota}
      data-caption={known ? caption : undefined}
      data-both={short !== undefined && long !== undefined}
    >
      {!known && <span className={css.reset}>{words.limitsUnknown}</span>}
      {short !== undefined && <Meter label={words.hours} pct={short} reset={windowReset} />}
      {long !== undefined && <Meter label={words.days} pct={long} reset={weekReset} />}
    </span>
  );
}

export function Limits({ subscription }: { subscription: Connection }) {
  const words = useCrewCopy();
  const limits = subscription.limits ?? {};
  const groups = (limits.groups ?? []).filter(
    (g) => usedPercent(g.window) !== undefined || usedPercent(g.week) !== undefined,
  );
  if (!groups.length) return <Windows limits={limits} caption={words.used} />;
  return (
    <span className={css.groups}>
      {groups.map((g, i) => (
        <span className={css.group} key={i}>
          <small title={g.name}>{g.name}</small>
          <Windows limits={g} />
        </span>
      ))}
    </span>
  );
}

function Team({
  data,
  people,
  confirmed,
}: {
  data: Directory;
  people: Member[];
  confirmed: readonly Connection[];
}) {
  const words = useCrewCopy();
  if (!people.length) return <span className={css.dim}>{words.emptyAssignment}</span>;
  return (
    <span
      className={css.stack}
      title={people.map((p) => p.name).join(", ")}
      aria-label={words.staff + " · " + people.map((p) => p.name).join(", ")}
    >
      {people.slice(0, 4).map((p) => (
        <Portrait key={p.id} member={p} interactive={operational(data, p, confirmed)} />
      ))}
      {people.length > 4 && <span>+{people.length - 4}</span>}
    </span>
  );
}

type Listing<T extends Item> = {
  data: Directory;
  item: T;
  go: (item: Item) => void;
  confirmed: readonly Connection[];
};
function MemberCard({ data, item, go, moves, confirmed }: Listing<Member> & { moves?: Transfers }) {
  const words = useCrewCopy();
  const profile = useContext(Profiles)[item.id];
  const isAgent = item.kind === "agent";
  const task = profile?.task;
  return (
    <CutFrame as="div" className={css.member} data-agent={isAgent} data-moving={!!moves} {...moves?.handle(item)}>
      <Portrait member={item} interactive={operational(data, item, confirmed)} />
      <button type="button" className={css.bio} onClick={() => go(item)}>
        <span className={css.name}>
          <strong>{item.name}</strong>
          {!moves && <ChevronRight />}
        </span>
        <span className={css.role}>{item.role || (isAgent ? words.agent : words.member)}</span>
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

function Chips({
  data,
  people,
  moves,
  confirmed,
}: {
  data: Directory;
  people: Member[];
  moves: Transfers;
  confirmed: readonly Connection[];
}) {
  const words = useCrewCopy();
  return (
    <div className={css.chips}>
      {people.map((person) => (
        <CutFrame as="span" className={css.chip} key={person.id} {...moves.handle(person)}>
          <GripVertical />
          <Portrait member={person} interactive={operational(data, person, confirmed)} />
          <button type="button" className={css.chipName} {...moves.grip(person)}>
            <strong>{person.name}</strong>
          </button>
        </CutFrame>
      ))}
      {!people.length && <span className={css.dim}>{words.emptyAssignment}</span>}
    </div>
  );
}

function ConnectionRow({
  data,
  item,
  go,
  moves,
  confirmed,
}: Listing<Connection> & {
  moves: Transfers;
}) {
  const words = useCrewCopy();
  const devices = machinesFor(data, item);
  const people = assignedTo(data, item.id);
  return (
    <CutFrame as="article" className={css.account} {...moves.target(item.id)}>
      <div className={css.record}>
        <span className={css.identifier}>
          <ProviderMark provider={item.provider} />
          <span>
            <strong>{displayName(item)}</strong>
            {providerSubtitle(item) && <small>{providerSubtitle(item)}</small>}
          </span>
        </span>
        <span className={css.owner}>
          <UserRound />
          {ownerName(data, item, words.noOwner)}
        </span>
        <span className={css.state} data-on={item.enabled}>
          {item.enabled ? words.enabled : words.disabled}
        </span>
        <span className={css.machines}>
          {devices.length ? (
            devices.map((pc) => (
              <span key={pc.id} data-on={pc.online} title={pc.online ? words.online : words.offline}>
                <Monitor />
                {pc.name}
              </span>
            ))
          ) : (
            <span className={css.dim}>{words.noMachine}</span>
          )}
        </span>
        <Limits subscription={item} />
      </div>
      <div className={css.staff}>
        <Chips data={data} people={people} moves={moves} confirmed={confirmed} />
        <Button variant="ghost" className={css.settings} onClick={() => go(item)}>
          <Settings2 />
          {words.configure}
        </Button>
      </div>
    </CutFrame>
  );
}

function MachineRow({ data, item, go, confirmed }: Listing<Machine>) {
  const words = useCrewCopy();
  const owner = data.members.find((m) => m.id === item.ownerId && m.kind === "human");
  const links = subscriptionsFor(data, item),
    people = data.members.filter((m) => m.kind === "agent" && machineFor(data, m)?.id === item.id);
  return (
    <CutFrame as="div" className={css.record}>
      <button type="button" className={css.openMachine} onClick={() => go(item)}>
        <span className={css.identifier}>
          <span className={css.badge}>
            <Server />
          </span>
          <span>
            <strong>{item.name}</strong>
            <small>{item.platform}</small>
            {item.ownerId && (
              <small className={css.machineOwner}>
                {words.owner} · {owner?.name ?? item.ownerId}
              </small>
            )}
          </span>
        </span>
      </button>
      <span className={css.state} data-on={item.online}>
        {item.online ? words.online : words.offline}
      </span>
      <span className={css.machines}>
        {links.length ? (
          links.map((s) => (
            <span key={s.id} data-on={s.enabled}>
              <Layers3 />
              {displayName(s)}
              {providerSubtitle(s) && " · " + providerSubtitle(s)}
            </span>
          ))
        ) : (
          <span className={css.dim}>{words.noSubscriptions}</span>
        )}
      </span>
      <Team data={data} people={people} confirmed={confirmed} />
      <ChevronRight className={css.arrow} />
    </CutFrame>
  );
}

export const groupings = (words: CrewWords) => ({
  members: { owner: words.byOwner, department: words.byDepartment },
  subscriptions: { all: words.allSubscriptions, owner: words.byOwner, provider: words.byProvider },
  machines: { all: words.allMachines, online: words.byStatus, platform: words.byPlatform },
});
type RosterProps = {
  confirmed: readonly Connection[];
  data: Directory;
  tab: Tab;
  groupBy: string;
  locked: boolean;
  departments: string[];
  change: (next: Directory, message: string) => void;
  items: Item[];
  go: (item: Item) => void;
};
export default function Roster({
  data,
  tab,
  groupBy,
  items,
  go,
  locked,
  change,
  departments,
  confirmed,
}: RosterProps) {
  const words = useCrewCopy();
  const profiles = useContext(Profiles);
  const groups = new Map<string, Item[]>();
  const byDepartment = tab === "members" && groupBy === "department";
  const department = (member: Member) =>
    (member.department ?? profiles[member.id]?.department ?? "").trim();
  const departmentList = [...new Set([...departments, ...data.members.map(department), ""])];
  const moves = useTransfers({
    field: byDepartment ? "department" : "subscriptionId",
    data,
    change,
    locked,
    source: byDepartment ? department : (m) => m.subscriptionId ?? "",
    targets: byDepartment
      ? departmentList.map((id) => ({ id, title: id || words.noDepartment }))
      : [
          ...data.subscriptions.map((s) => ({
            id: s.id,
            title: displayName(s),
            detail: [
              providerSubtitle(s),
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
  const unassigned =
    tab === "subscriptions" && items.length === data.subscriptions.length && items.length
      ? data.members.filter((m) => m.kind === "agent" && !connectionFor(data, m))
      : [];
  function group(item: Item) {
    if ("kind" in item) {
      return department(item);
    }
    if ("provider" in item) {
      if (groupBy === "owner") return ownerName(data, item, words.noOwner);
      if (groupBy === "provider") return displayProvider(item.provider);
    }
    if ("online" in item) {
      if (groupBy === "online") return item.online ? words.online : words.offline;
      if (groupBy === "platform") return item.platform;
    }
    return "";
  }
  for (const item of items) {
    const title = group(item);
    const section = groups.get(title) ?? [];
    section.push(item);
    groups.set(title, section);
  }
  // Keep a vacated department as a destination even when its last member moved.
  const initialDepartments = new Set(departments.map((dept) => dept.trim()));
  if (byDepartment && items.length === data.members.length && items.length) {
    for (const dept of departmentList)
      if (!groups.has(dept) && (initialDepartments.has(dept) || moves.target(dept)["data-target"]))
        groups.set(dept, []);
  }
  const sections = [...groups];
  if (byDepartment) sections.sort(([a], [b]) => departmentList.indexOf(a) - departmentList.indexOf(b));
  if (tab === "members" && !byDepartment) {
    return (
      <div className={css.roster} data-list="members" data-group="owner">
        <Tree data={data} items={items} moves={moves} locked={locked} go={go} confirmed={confirmed} />
        {moves.chooser}
      </div>
    );
  }
  return (
    <div className={css.roster} data-list={tab} data-group={groupBy}>
      {tab !== "members" && items.length > 0 && (
        <div className={css.heading}>
          <span>{tab === "machines" ? words.machine : words.subscription}</span>
          {tab === "subscriptions" && <span>{words.owner}</span>}
          <span>{words.status}</span>
          <span>{tab === "machines" ? words.subscriptions : words.machines}</span>
          {tab === "machines" && <span>{words.staff}</span>}
          {tab === "subscriptions" && <span>{words.used}</span>}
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
            {records.map((item) =>
              "kind" in item ? (
                <MemberCard
                  moves={byDepartment && !locked && item.kind === "agent" ? moves : undefined}
                  key={item.id}
                  item={item}
                  data={data}
                  go={go}
                  confirmed={confirmed}
                />
              ) : "provider" in item ? (
                <ConnectionRow
                  key={item.id}
                  item={item}
                  data={data}
                  go={go}
                  moves={moves}
                  confirmed={confirmed}
                />
              ) : (
                <MachineRow key={item.id} item={item} data={data} go={go} confirmed={confirmed} />
              ),
            )}
            {!records.length && <p className={css.vacant}>{words.noMembers}</p>}
          </div>
        </section>
      ))}
      {unassigned.length > 0 && (
        <section className={css.unassigned} {...moves.target("")}>
          <h4 className={css.title}>
            {words.noSubscription}
            <span>{unassigned.length}</span>
          </h4>
          <Chips data={data} people={unassigned} moves={moves} confirmed={confirmed} />
        </section>
      )}
      {moves.chooser}
    </div>
  );
}

function Tree({
  data,
  items,
  go,
  moves,
  locked,
  confirmed,
}: Pick<RosterProps, "data" | "items" | "go" | "locked" | "confirmed"> & { moves: Transfers }) {
  const words = useCrewCopy();
  const people = items.filter((i): i is Member => "kind" in i);
  const owners = data.members.filter((m) => m.kind === "human");
  const agents = people.filter((m) => m.kind === "agent");
  const searching = people.length !== data.members.length;
  const links = (s: Connection) => agents.filter((m) => m.subscriptionId === s.id);
  const idle = agents.filter((m) => !connectionFor(data, m));
  const rows = (members: Member[]) =>
    members.length ? (
      <div className={css.records}>
        {members.map((member) => (
          <MemberCard
            key={member.id}
            data={data}
            item={member}
            go={go}
            moves={locked ? undefined : moves}
            confirmed={confirmed}
          />
        ))}
      </div>
    ) : (
      <p className={css.vacant}>{words.emptyAssignment}</p>
    );
  function branch(sub: Connection) {
    const devices = machinesFor(data, sub);
    return (
      <article key={sub.id} className={css.branch} {...moves.target(sub.id)}>
        <button type="button" className={css.node} onClick={() => go(sub)}>
          <Layers3 />
          <strong>{displayName(sub)}</strong>
          {providerSubtitle(sub) && <span>{providerSubtitle(sub)}</span>}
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
      </article>
    );
  }
  const orphans = data.subscriptions.filter(
    (s) => !owners.some((m) => m.id === s.ownerId) && (!searching || links(s).length),
  );
  const unassignTarget = moves.target("");
  return (
    <>
      {owners.map((owner) => {
        const listed = people.some((m) => m.id === owner.id);
        const subscriptions = data.subscriptions.filter(
          (s) => s.ownerId === owner.id && (listed || links(s).length),
        );
        if (!listed && !subscriptions.length) return null;
        return (
          <div className={css.root} key={owner.id}>
            <button type="button" className={css.ownerNode} onClick={() => go(owner)}>
              <Portrait member={owner} />
              <strong>{owner.name}</strong>
              <span>{owner.role}</span>
              <ChevronRight />
            </button>
            {subscriptions.map(branch)}
          </div>
        );
      })}
      {orphans.length > 0 && (
        <div className={css.root}>
          <h4>{words.noOwner}</h4>
          {orphans.map(branch)}
        </div>
      )}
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
