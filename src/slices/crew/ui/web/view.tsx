import { Button, CutFrame, Notice, Select } from "#controls";
import { useCopy } from "#locale";
import { connectionCopy } from "./connectCopy";
import { skillIds } from "./skills";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { canStart, linkIssue, availableConnections, operational } from "./connectionFlow";
import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import type { CrewPanelProps, Directory, Member } from "@contract";
import {
  ArrowLeft,
  ChevronRight,
  Layers3,
  Link2,
  MessagesSquare,
  Monitor,
  MonitorSmartphone,
  Smartphone,
  PencilLine,
  Plus,
  Power,
  Search,
  UserRound,
  Users,
  UserPlus,
  X,
  Coffee,
  Building2,
} from "lucide-react";
import {
  assignedTo,
  isExcluded,
  itemName,
  connectionFor,
  machineFor,
  subscriptionsFor,
  matches,
  ownerName,
  providerSubtitle,
  put,
  type Item,
  type Tab,
} from "./directory";
import Editor from "./Editor";
import Profile from "./MemberProfile";
import Connect from "./Connect";
import { ProviderMark } from "./ProviderMark";
import Roster, { groupings, Profiles, Portrait, Limits, Chat } from "./Roster";
import styles from "./crew.module.css";

const makeTabs = (words: CrewWords) =>
  ({
    members: { title: words.people, add: words.addAgent, icon: Users, empty: words.emptyPeople },
    subscriptions: {
      title: words.subscriptions,
      add: words.addSubscription,
      icon: Layers3,
      empty: words.emptySubscriptions,
    },
    machines: {
      title: words.devices,
      add: words.addMachine,
      icon: MonitorSmartphone,
      empty: words.emptyMachines,
    },
  }) as const;
const blank: Directory = { members: [], subscriptions: [], machines: [] };
const idOf = (item: Item): Tab =>
  "kind" in item ? "members" : "provider" in item ? "subscriptions" : "machines";
const kindName = (m: Member, words: CrewWords) => (m.kind === "agent" ? words.agent : words.human);

function Emblem({ item }: { item: Item }) {
  if ("kind" in item) return <Portrait member={item} />;
  if ("provider" in item) return <ProviderMark provider={item.provider} />;
  return (
    <span className={styles.emblem} data-kind={idOf(item)}>
      <Monitor aria-hidden />
    </span>
  );
}

function labelFor(d: Directory, item: Item, words: CrewWords) {
  if ("online" in item) return { text: item.online ? words.online : words.offline, ok: item.online };
  if ("provider" in item)
    return { text: item.enabled ? words.enabled : words.disabled, ok: item.enabled };
  if (item.kind === "human" && d.subscriptions.some((s) => s.ownerId === item.id))
    return { text: words.owner, ok: true };
  const sub = connectionFor(d, item);
  const machine = machineFor(d, item);
  if (sub && !sub.enabled) return { text: words.subOff, ok: false };
  if (item.subscriptionId && !sub) return { text: words.missingSub, ok: false };
  if (machine && !machine.online) return { text: words.offlineMachine, ok: false };
  if (!sub && !machine) return { text: words.noLinks, ok: false };
  if (!sub) return { text: words.noSubscription, ok: false };
  return { text: words.connected, ok: true };
}

function ItemRow({
  item,
  data,
  selected,
  context,
  go,
}: {
  item: Item;
  data: Directory;
  selected?: boolean;
  context?: Tab;
  go: (item: Item) => void;
}) {
  const words = useCrewCopy();
  const status = labelFor(data, item, words);
  const profiles = useContext(Profiles);
  const primary =
    "kind" in item
      ? item.role || kindName(item, words)
      : "provider" in item
        ? providerSubtitle(item)
        : item.platform;
  const showMeta = !("kind" in item) || !!context;
  const connection = "kind" in item ? connectionFor(data, item) : undefined;
  const machine =
    "kind" in item
      ? machineFor(data, item)
      : "provider" in item
        ? data.machines.find((m) => m.id === item.machineId)
        : item;
  return (
    <CutFrame as="div" className={styles.item} aria-current={selected ? "true" : undefined}>
      {"kind" in item ? <Portrait member={item} interactive={operational(data, item)} /> : <Emblem item={item} />}
      <button type="button" className={styles.itemBody} onClick={() => go(item)}>
        <span className={styles.name}>
          <strong>{itemName(item)}</strong>
          {showMeta && <i data-on={status.ok} title={status.text} aria-label={status.text} />}
        </span>
        {primary && <span className={styles.secondary}>{primary}</span>}
        {showMeta ? (
          <span className={styles.links}>
            {context === "subscriptions" ? null : "kind" in item ? (
              <>
                <Layers3 />
                {connection ? itemName(connection) : words.noSubscription}
              </>
            ) : "provider" in item ? (
              <>
                <UserRound />
                {ownerName(data, item, words.noOwner)}
              </>
            ) : (
              <>
                <Users />
                {
                  data.members.filter(
                    (m) => m.kind === "agent" && !isExcluded(m) && machineFor(data, m)?.id === item.id,
                  ).length
                }
              </>
            )}
            {context === "machines" ? null : "online" in item ? (
              <>
                <Layers3 />
                {subscriptionsFor(data, item).length}
              </>
            ) : (
              <>
                <Monitor />
                {machine?.name ?? words.noMachine}
              </>
            )}
          </span>
        ) : (
          profiles[item.id]?.task && <span className={styles.links}>{profiles[item.id]?.task}</span>
        )}
      </button>
      <ChevronRight className={styles.forward} />
    </CutFrame>
  );
}

type LinkProps = {
  title: string;
  record?: Item;
  hint?: string;
  go: (item: Item) => void;
  fallback?: string;
};
function Link({ title, record, hint, go, fallback }: LinkProps) {
  return (
    <button
      className={styles.link}
      type="button"
      disabled={!record}
      onClick={() => record && go(record)}
    >
      <span className={styles.mini}>{title}</span>
      <span className={styles.inline}>
        {record && <Emblem item={record} />}
        <strong>{record ? itemName(record) : fallback}</strong>
        <ChevronRight />
      </span>
      {hint && <span>{hint}</span>}
    </button>
  );
}

type CardProps = {
  data: Directory;
  item: Directory["machines"][number] | Directory["subscriptions"][number];
  go: (item: Item) => void;
  edit: () => void;
  change: (d: Directory, notice: string) => void;
  locked: boolean;
};
function Detail({ data, item, go, edit, change, locked }: CardProps) {
  const words = useCrewCopy();
  const status = labelFor(data, item, words);
  const members =
    "provider" in item
      ? assignedTo(data, item.id)
      : data.members.filter(
          (m) => m.kind === "agent" && !isExcluded(m) && machineFor(data, m)?.id === item.id,
        );
  const owned = "online" in item ? subscriptionsFor(data, item) : [];
  const pc = "provider" in item ? data.machines.find((m) => m.id === item.machineId) : undefined;
  const deviceOwner =
    "online" in item ? data.members.find((m) => m.id === item.ownerId && m.kind === "human") : undefined;
  const subtitle =
    "provider" in item
      ? providerSubtitle(item)
      : [item.platform, deviceOwner?.name].filter(Boolean).join(" · ");
  function toggle() {
    if (locked) return;
    if ("provider" in item)
      change(
        { ...data, subscriptions: put(data.subscriptions, { ...item, enabled: !item.enabled }) },
        item.enabled ? words.subPaused : words.subActive,
      );
  }
  return (
    <>
      <div className={styles.head}>
        <Emblem item={item} />
        <div className={styles.identity}>
          <h3>{itemName(item)}</h3>
          {subtitle && <p>{subtitle}</p>}
          <span className={styles.state} data-on={status.ok}>
            <i data-on={status.ok} />
            {status.text}
          </span>
        </div>
        <div className={styles.actions}>
          <Button className={styles.button} disabled={locked} onClick={() => edit()}>
            <PencilLine />
            {words.edit}
          </Button>
          {"provider" in item && (
            <Button className={styles.button} disabled={locked} onClick={toggle}>
              <Power />
              {status.ok ? words.disable : words.enable}
            </Button>
          )}
        </div>
      </div>
      {"provider" in item && (
        <div className={styles.duo}>
          <Link
            title={words.owner}
            record={data.members.find((m) => m.id === item.ownerId && m.kind === "human")}
            hint={data.members.find((m) => m.id === item.ownerId)?.role}
            fallback={words.none}
            go={go}
          />
          <Link
            title={words.machine}
            record={pc}
            hint={pc ? pc.platform + " · " + (pc.online ? words.online : words.offline) : undefined}
            fallback={words.chooseMachine}
            go={go}
          />
        </div>
      )}
      {"provider" in item && (
        <div className={styles.usage}>
          <h4>{words.used}</h4>
          <Limits subscription={item} />
        </div>
      )}
      {"online" in item ? (
        <Section title={words.deviceSubscriptions} count={owned.length}>
          {!owned.length && <p className={styles.info}>{words.noDeviceSubscriptions}</p>}
          {owned.map((s) => (
            <ItemRow key={s.id} data={data} item={s} go={go} />
          ))}
        </Section>
      ) : null}
      <Section title={words.staff} count={members.length}>
        {!members.length && <p className={styles.info}>{words.noStaff}</p>}
        {members.map((m) => (
          <ItemRow key={m.id} context={idOf(item)} data={data} item={m} go={go} />
        ))}
      </Section>
    </>
  );
}

function Section({ title, count, children }: { title: string; count: number; children: ReactNode }) {
  return (
    <section className={styles.section}>
      <header>
        <h4>
          {title}
          <span>{count}</span>
        </h4>
      </header>
      <div className={styles.grid}>{children}</div>
    </section>
  );
}

type Screen = "list" | "detail" | "edit" | "add";
export default function View({
  directory,
  onChange,
  profiles = {},
  initialMemberId,
  onInvite,
  onMeeting,
  memberTools,
  memberLife,
  loadModels,
  onLive,
  canLink,
  onTalk,
  onTerminal,
  onExclude,
  machinePanel,
  phonePanel,
  lifePanel,
  departmentsPanel,
  extraDepartments,
  paused = false,
  startAdding = false,
}: CrewPanelProps) {
  const words = useCrewCopy();
  const tabs = makeTabs(words);
  const direct = directory?.members.find((m) => m.id === initialMemberId);
  const [tab, choose] = useState<Tab>(direct ? "members" : "subscriptions");
  const [phones, showPhones] = useState(false);
  const [life, showLife] = useState(false);
  const [showDepts, setShowDepts] = useState(false);
  const [screen, setScreen] = useState<Screen>(startAdding ? "add" : direct ? "detail" : "list");
  const [selected, select] = useState(direct?.id ?? "");
  const [query, search] = useState("");
  const [groups, group] = useState({ members: "owner", subscriptions: "all", machines: "all" });
  const [notice, lastAction] = useState("");

  const panel = useRef<HTMLDivElement>(null);
  const data = directory ?? blank;
  const [initialDepartments] = useState(() =>
    data.members.map((member) => member.department ?? profiles[member.id]?.department ?? ""),
  );
  const departments = [
    ...new Set([...initialDepartments, ...(extraDepartments ?? []).map((name) => name.trim()).filter(Boolean)]),
  ];
  const records: Item[] = data[tab];
  const current = records.find((i) => i.id === selected);
  // Excluded members stay in the record (an old link still opens their card) but are not listed.
  const aboard: Item[] = tab === "members" ? data.members.filter((m) => !isExcluded(m)) : records;
  const locked = paused || !onChange;
  const linkText = useCopy(connectionCopy);
  const issue = linkIssue({ onLive, canLink });
  const visibleProfiles = { ...profiles };
  const confirmed = availableConnections(data);
  for (const m of data.members)
    if (m.kind === "agent" && visibleProfiles[m.id] && !operational(data, m, confirmed)) {
      visibleProfiles[m.id] = { ...visibleProfiles[m.id], task: undefined };
    }
  const contactable = data.members.filter(
    (m) =>
      !isExcluded(m) && operational(data, m, confirmed) && profiles[m.id]?.status !== "Покинул экипаж",
  );
  const showMeeting = tab === "members" && screen === "list" && !!onMeeting && contactable.length > 0;
  const needConnection = tab === "members" && !confirmed.length;
  const emptyCrew =
    tab === "members" && screen === "list" && !data.members.some((m) => m.kind === "agent" && !isExcluded(m));
  const canAdd =
    !!onChange &&
    ((tab === "members" && !needConnection) || (tab !== "machines" && canStart({ onLive, canLink })));
  const addLabel = needConnection ? words.linkSubscription : tabs[tab].add;
  function addRecord() {
    if (!canAdd || locked) return;
    navigate(needConnection ? "subscriptions" : tab, "", "add");
  }
  const filtered = aboard.filter(
    (i) =>
      matches(data, i, query) ||
      ("kind" in i &&
        [i.department ?? profiles[i.id]?.department, profiles[i.id]?.task].some((value) =>
          value?.toLocaleLowerCase("ru").includes(query.trim().toLocaleLowerCase("ru")),
        )),
  );
  const choosing = tab === "subscriptions" && screen === "add";
  const editing = screen === "add" || screen === "edit";
  function change(next: Directory, message: string) {
    if (locked) return;
    const synced = {
      ...next,
      members: next.members.map((member) =>
        member.kind === "agent" && member.skills?.length
          ? { ...member, skills: skillIds(member) }
          : member,
      ),
    };

    onChange?.(synced);
    lastAction(message);
  }
  function navigate(target: Tab, id = "", mode: Screen = "list") {
    showPhones(false);
    showLife(false);
    setShowDepts(false);
    choose(target);
    select(id);
    setScreen(mode);
    search("");
    lastAction("");
    if (panel.current) panel.current.scrollTop = 0;
  }
  function go(item: Item) {
    const keep = idOf(item) === tab;
    navigate(idOf(item), item.id, "detail");
    if (keep) search(query);
  }
  function save(next: Directory, item: Item) {
    if (locked) return;
    go(item);
    change(next, screen === "add" ? words.added + " · " + itemName(item) : words.saved);
  }
  function back() {
    navigate(tab, current?.id, screen === "edit" ? "detail" : "list");
  }
  useEffect(() => {
    if (!notice) return;
    const handle = window.setTimeout(() => lastAction(""), 3500);
    return () => window.clearTimeout(handle);
  }, [notice]);
  useEffect(() => {
    if (startAdding) navigate("subscriptions", "", "add");
  }, [startAdding]);

  return (
    <Profiles.Provider value={visibleProfiles}>
      <Chat.Provider value={onTalk}>
        <div
          className={styles.panel}
          data-active={screen !== "list"}
          onKeyDown={(e) => {
            if (e.key === "Escape" && screen !== "list") {
              e.stopPropagation();
              e.preventDefault();
              back();
            }
          }}
        >
          <nav className={styles.tabs} aria-label={words.directory}>
            {(["subscriptions", "members", "machines"] as Tab[]).map((key) => {
              const { title, icon: Icon } = tabs[key];
              return (
                <button
                  type="button"
                  key={key}
                  aria-label={title}
                  aria-pressed={!life && !showDepts && tab === key}
                  onClick={() => navigate(key)}
                >
                  <Icon />
                  {title}
                  {key !== "machines" && (
                    <span>
                      {key === "members" ? data.members.filter((m) => !isExcluded(m)).length : data[key].length}
                    </span>
                  )}
                </button>
              );
            })}
            {departmentsPanel && (
              <button
                type="button"
                aria-label={words.departmentsTab}
                aria-pressed={showDepts}
                onClick={() => {
                  navigate(tab);
                  setShowDepts(true);
                }}
              >
                <Building2 />
                {words.departmentsTab}
              </button>
            )}
            {lifePanel && (
              <button
                type="button"
                aria-label={words.lifeAboard}
                aria-pressed={life}
                onClick={() => {
                  navigate(tab);
                  showLife(true);
                }}
              >
                <Coffee />
                {words.lifeAboard}
              </button>
            )}
          </nav>
          {paused && (
            <div role="status" className={styles.paused}>
              {words.paused}
            </div>
          )}
          {!life && !showDepts && tab === "machines" && screen === "list" && phonePanel && (
            <nav className={styles.deviceGroups} aria-label={words.devices}>
              <button type="button" aria-pressed={!phones} onClick={() => showPhones(false)}>
                <Monitor /> {words.machines}
              </button>
              <button type="button" aria-pressed={phones} onClick={() => showPhones(true)}>
                <Smartphone /> {words.phones}
              </button>
            </nav>
          )}
          {showDepts && departmentsPanel ? (
            <div className={styles.phones} data-embedded="true">
              {departmentsPanel}
            </div>
          ) : life && lifePanel ? (
            <div className={styles.phones} data-embedded="true">
              {lifePanel}
            </div>
          ) : tab === "machines" && phones && phonePanel ? (
            <div className={styles.phones} data-embedded="true">
              {phonePanel}
            </div>
          ) : (
          <div className={styles.columns} data-wide={choosing}>
            <div className={styles.catalog}>
              <div
                className={styles.tools}
                data-invite={
                  (!!onInvite || showMeeting) && tab === "members" && screen === "list" && canAdd && !emptyCrew
                }
              >
                <label>
                  <Search />
                  <input
                    aria-label={words.search}
                    placeholder={words.search}
                    type="search"
                    value={query}
                    onChange={(e) => search(e.target.value)}
                  />
                </label>
                {screen === "list" && (
                  <div className={styles.groupBy}>
                    <Select
                      aria-label={words.groupBy}
                      value={groups[tab]}
                      options={Object.entries(groupings(words)[tab]).map(([key, title]) => ({
                        value: key,
                        label: title,
                      }))}
                      onChange={(value) => group({ ...groups, [tab]: value })}
                    />
                  </div>
                )}
                {showMeeting && (
                  <Button
                    className={styles.meeting}
                    disabled={paused}
                    title={words.meeting}
                    aria-label={words.meeting}
                    onClick={() => !paused && onMeeting?.(contactable.map((m) => m.id))}
                  >
                    <MessagesSquare />
                    <span>{words.meeting}</span>
                  </Button>
                )}
                {tab === "members" && onInvite && screen === "list" && (
                  <Button
                    className={styles.invite}
                    disabled={locked}
                    title={words.invite}
                    aria-label={words.invite}
                    onClick={onInvite}
                  >
                    <UserPlus />
                    <span>{words.invite}</span>
                  </Button>
                )}
                {canAdd && !emptyCrew && !editing && (
                  <Button
                    variant="primary"
                    className={styles.primary}
                    aria-label={addLabel}
                    title={addLabel}
                    disabled={locked}
                    onClick={addRecord}
                  >
                    <Plus />
                    <span>{screen === "list" ? addLabel : words.add}</span>
                  </Button>
                )}
              </div>
              {screen === "list" && (
                <span className={styles.announcement} role="status">
                  {notice}
                </span>
              )}
              <div className={styles.list} key={tab + ":" + groups[tab] + ":" + (screen === "list")}>
                {screen === "list" && tab === "machines" && machinePanel && (
                  <div className={styles.machinePanel} data-embedded="true">
                    {machinePanel}
                  </div>
                )}
                {screen === "list" ? (
                  <Roster
                    confirmed={confirmed}
                    locked={locked}
                    change={change}
                    departments={departments}
                    data={data}
                    tab={tab}
                    groupBy={groups[tab]}
                    items={filtered}
                    go={go}
                  />
                ) : (
                  filtered.map((item) => (
                    <ItemRow
                      key={item.id}
                      data={data}
                      item={item}
                      go={go}
                      selected={item.id === current?.id && screen !== "add"}
                    />
                  ))
                )}
                {emptyCrew && canAdd && (
                  <div className={styles.hire}>
                    <Button
                      variant="primary"
                      className={styles.primary}
                      onClick={addRecord}
                      disabled={locked}
                    >
                      {needConnection ? <Link2 /> : <UserPlus />}
                      {addLabel}
                    </Button>
                  </div>
                )}
                {issue &&
                  screen === "list" &&
                  (tab === "subscriptions" || emptyCrew) &&
                  !confirmed.length &&
                  data.members.length > 0 && (
                    <div className={styles.reason}>
                      <Notice>{linkText[issue]}</Notice>
                    </div>
                  )}
                {!filtered.length && (
                  <div className={styles.empty}>
                    <Search />
                    <p>{query.trim() ? words.emptyResult : tabs[tab].empty}</p>
                    {query.trim() && (
                      <Button className={styles.button} onClick={() => search("")}>
                        {words.clear}
                      </Button>
                    )}
                  </div>
                )}
              </div>
            </div>
            {screen !== "list" && (
              <div ref={panel} className={styles.detail}>
                {!editing && tab !== "members" && (
                  <Button variant="ghost" className={styles.back} onClick={back}>
                    <ArrowLeft />
                    {words.back}
                  </Button>
                )}
                {notice && (
                  <div role="status" className={styles.feedback}>
                    {notice}
                    <button
                      title={words.hide}
                      type="button"
                      aria-label={words.dismiss}
                      onClick={() => lastAction("")}
                    >
                      <X />
                    </button>
                  </div>
                )}
                {tab === "members" && (screen === "add" || (current && "kind" in current)) ? (
                  <Profile
                    key={[
                      selected,
                      screen,
                      current && "kind" in current ? (current.subscriptionId ?? "") : "",
                      ...(current && "kind" in current
                        ? [
                            connectionFor(data, current)?.profileId ?? "",
                            connectionFor(data, current)?.provider ?? "",
                            connectionFor(data, current)?.machineId ?? "",
                          ]
                        : []),
                    ].join(":")}
                    data={data}
                    member={screen === "add" || !current || !("kind" in current) ? undefined : current}
                    onLive={onLive}
                    canLink={canLink}
                    memberTools={memberTools}
                    memberLife={memberLife}
                    loadModels={loadModels}
                    locked={locked}
                    onTerminal={onTerminal}
                    onExclude={onExclude}
                    save={save}
                    cancel={back}
                  />
                ) : choosing ? (
                  <Connect onLive={onLive} canLink={canLink} data={data} locked={locked} cancel={back} />
                ) : editing && current && !("kind" in current) ? (
                  <Editor
                    key={tab + ":" + screen + ":" + selected}
                    data={data}
                    current={current}
                    locked={locked}
                    cancel={back}
                    save={save}
                  />
                ) : current && !("kind" in current) ? (
                  <Detail
                    data={data}
                    item={current}
                    go={go}
                    locked={locked}
                    edit={() => navigate(tab, current.id, "edit")}
                    change={change}
                  />
                ) : (
                  <div className={styles.empty}>
                    <Users />
                    <h3>{tabs[tab].empty}</h3>
                    {canAdd && (
                      <Button
                        variant="primary"
                        className={styles.primary}
                        disabled={locked}
                        onClick={addRecord}
                      >
                        <Plus />
                        {addLabel}
                      </Button>
                    )}
                  </div>
                )}
              </div>
            )}
          </div>
          )}
        </div>
      </Chat.Provider>
    </Profiles.Provider>
  );
}
