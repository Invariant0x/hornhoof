import { useComputerMove } from "./computerMove";
import { Back, Button, CutFrame, Notice, SearchField, Select, Tabs, dashedFrame } from "#controls";
import { useCopy } from "#locale";
import { connectionCopy } from "./connectCopy";
import { skillIds } from "./skills";
import { spelled } from "./profiles";
import { ActionLine } from "./ActionLine";
import { useCrewCopy, type CrewWords } from "./crewCopy";
import { RemoveSubscription } from "./RemoveSubscription";
import { canStart, linkIssue, availableConnections, operational, mayChange, isOwn } from "./connectionFlow";
import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { saveNotice } from "./saveNotice";
import { Tokens } from "./Tokens";
import type { Connection, CrewPanelProps, Directory, Member } from "@contract";
import {
  ChevronRight,
  Layers3,
  LoaderCircle,
  Link2,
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
} from "lucide-react";
import {
  agentsOnMachine,
  assignedTo,
  isExcluded,
  rosterMembers,
  itemName,
  connectionFor,
  machineFor,
  subscriptionsFor,
  matches,
  machinesFor,
  ownerName,
  providerSubtitle,
  put,
  type Item,
  type Tab,
} from "./directory";
import { entries, shownRows, standsFor, withItsOthers } from "./entries";
import { PHONES } from "./aboard";
import { connectionStatus, rowStatus, signsIn } from "./catalog";
import Editor from "./Editor";
import { cardOf, useFollowAddress, useListReturn } from "./openCard";
import Profile from "./MemberProfile";
import { DutyHint } from "./DutyHint";
import { declineDuties, openDuties, type Duty } from "./duties";
import Connect from "./Connect";
import { ProviderMark } from "./ProviderMark";
import { CapNote, Reserve, ReserveMark, useCapHandle } from "./CapControl";
import { ComputerTotals, MachineCapacity, MachineSpec } from "./MachineCapacity";
import type { Order } from "./subscriptionOrder";
import Roster, { groupings, Profiles, Portrait, Limits, PeriodLabel, useHireState } from "./Roster";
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
  if ("provider" in item) return connectionStatus(item, words);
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
  records,
}: {
  item: Item;
  /** F100: the records of the one subscription this row stands for. */
  records?: Connection[];
  data: Directory;
  selected?: boolean;
  context?: Tab;
  go: (item: Item) => void;
}) {
  const words = useCrewCopy();
  const status = records ? rowStatus(records, words) : labelFor(data, item, words);
  const profiles = useContext(Profiles);
  const primary =
    "kind" in item
      ? item.role || kindName(item, words)
      : "provider" in item
        ? providerSubtitle(item, words.localModel)
        : item.platform;
  const showMeta = !("kind" in item) || !!context;
  const connection = "kind" in item ? connectionFor(data, item) : undefined;
  const machine =
    "kind" in item
      ? machineFor(data, item)
      : "provider" in item
        ? undefined
        : item;
  const computers =
    "provider" in item
      ? (records ?? [item]).flatMap((s) => machinesFor(data, s).map((m) => m.name)).join(", ")
      : machine?.name;
  return (
    <CutFrame as="div" className={styles.item} aria-current={selected ? "true" : undefined}>
      {"kind" in item ? <Portrait member={item} /> : <Emblem item={item} />}
      <button type="button" className={styles.itemBody} onClick={() => go(item)}>
        <span className={styles.name}>
          <strong>{itemName(item)}</strong>
          {showMeta && <i data-on={status.ok} title={status.text} aria-label={status.text} />}
        </span>
        {primary && <span className={styles.secondary}>{primary}</span>}
        {"kind" in item && <ReserveMark data={data} member={item} />}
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
                {agentsOnMachine(data, item.id).length}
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
                {computers || words.noMachine}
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
  machineResources?: CrewPanelProps["machineResources"];
  data: Directory;
  item: Directory["machines"][number] | Directory["subscriptions"][number];
  go: (item: Item) => void;
  edit: () => void;
  change: (d: Directory, notice: string) => unknown;
  locked: boolean;
  onSignIn?: CrewPanelProps["onSignIn"];
  loadTokens?: CrewPanelProps["loadTokens"];
  onDeleteSignIn?: CrewPanelProps["onDeleteSignIn"];
  deleted?: () => void;
};

/** F45: the usage of a subscription, and the project's threshold and reserve. */
type UsageProps = Pick<CardProps, "data" | "change" | "locked" | "onSignIn"> & { item: Connection };
function Usage({ data, item, change, locked, onSignIn }: UsageProps) {
  const words = useCrewCopy();
  const save = (next: Connection) =>
    change({ ...data, subscriptions: put(data.subscriptions, next) }, words.saved);
  const threshold = useCapHandle(item, locked, (cap) => {
    const { cap: _was, ...rest } = item;
    return save(cap < 100 ? { ...rest, cap } : rest);
  });
  const again = onSignIn && !locked && signsIn(item);
  return (
    <>
      <div className={styles.usage}>
        <h4>{words.used}</h4>
        <span className={styles.gauges}>
          <Limits
            subscription={item}
            threshold={threshold}
            signIn={again ? () => onSignIn(item) : undefined}
          />
          <CapNote data={data} subscription={item} />
        </span>
      </div>
      <Reserve
        data={data}
        subscription={item}
        locked={locked}
        choose={(id) => {
          if (locked) return;
          const { reserveId: _was, ...rest } = item;
          void save(id ? { ...rest, reserveId: id } : rest);
        }}
      />
    </>
  );
}
export function Detail({ data, item, go, edit, change, locked, machineResources, onSignIn, loadTokens, onDeleteSignIn, deleted }: CardProps) {
  const words = useCrewCopy();
  const resources = "online" in item ? machineResources?.[item.id] : undefined;
  const status = labelFor(data, item, words);
  const members =
    "provider" in item
      ? assignedTo(data, item.id)
      : agentsOnMachine(data, item.id);
  const owned = "online" in item ? subscriptionsFor(data, item) : [];
  // The computer of this record stands in its tile; these are the same subscription on the other ones.
  const others =
    "provider" in item
      ? entries(data, withItsOthers(data.subscriptions, item))[0]!.records.filter((s) => s.id !== item.id)
      : [];
  const pc = "provider" in item ? data.machines.find((m) => m.id === item.machineId) : undefined;
  const deviceOwner =
    "online" in item ? data.members.find((m) => m.id === item.ownerId && m.kind === "human") : undefined;
  const subtitle =
    "provider" in item
      ? providerSubtitle(item, words.localModel)
      : <><MachineSpec resources={resources} fallback={item.platform} />{deviceOwner && " · " + deviceOwner.name}</>;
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
          <h3 title={"provider" in item ? itemName(item) : undefined}>{itemName(item)}</h3>
          {subtitle && <p title={"provider" in item ? String(subtitle) : undefined}>{subtitle}</p>}
          <span className={styles.state} data-on={status.ok} data-warn={"warn" in status ? status.warn : undefined}>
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
              {item.enabled ? words.disable : words.enable}
            </Button>
          )}
          {"provider" in item && onDeleteSignIn && (
            <RemoveSubscription key={item.id} {...{ data, item, change, locked }} remove={onDeleteSignIn} done={() => deleted?.()} />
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
      {others.length > 0 && (
        <Section title={words.otherMachines} count={others.length}>
          {others.map((record) => (
            <Button key={record.id} className={styles.button} onClick={() => go(record)}>
              <Monitor />
              {machinesFor(data, record)[0]?.name ?? words.noMachine}
            </Button>
          ))}
        </Section>
      )}
      {"provider" in item && <Usage key={item.id} {...{ data, item, change, locked, onSignIn }} />}
      {"provider" in item && loadTokens && <Tokens key={"tokens " + item.id} accounts={withItsOthers(data.subscriptions, item)} machines={data.machines} load={loadTokens} />}
      {resources && <MachineCapacity resources={resources} detail />}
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
  memberTools,
  personTools,
  memberLife,
  loadModels,
  loadRuntime,
  loadTokens,
  terminalOpen,
  onOpenMember,
  initialCardId,
  onOpenCard,
  tab: hostTab,
  onTab,
  onLive,
  canLink,
  onSignIn,
  onDeleteSignIn,
  viewer,
  periodLabel,
  onTerminal,
  onChat,
  onExclude,
  machineResources,
  onlinePhones = 0,
  devicesLoading,
  machinePanel,
  machineDetail,
  phonePanel,
  extraDepartments,
  repositoryConnected,
  paused = false,
  startAdding = false,
}: CrewPanelProps) {
  const words = useCrewCopy();
  const tabs = makeTabs(words);
  const direct = directory?.members.find((m) => m.id === initialMemberId);
  // U1-2: adding opens Subscriptions, a member's address opens Team, otherwise the host's subtab.
  const [tab, choose] = useState<Tab>(startAdding ? "subscriptions" : direct ? "members" : (hostTab ?? "members"));
  const card = initialCardId === PHONES ? undefined : initialCardId;
  const [phones, setPhones] = useState(initialCardId === PHONES);
  const [screen, setScreen] = useState<Screen>(startAdding ? "add" : direct || card ? "detail" : "list");
  const [selected, select] = useState(direct?.id ?? card ?? "");
  const [query, search] = useState("");
  const [order, sort] = useState<Order>();
  const [groups, group] = useState({ members: "owner", subscriptions: "all", machines: "all" });
  // A refusal takes the warning look of the line, a result stays green.
  const [{ text: notice, refused, stays }, setLine] = useState({ text: "", refused: false, stays: false });
  const lastAction = (text: string, refused = false, stays = refused) => setLine({ text, refused, stays });
  const refuse = (text: string) => lastAction(text, true);
  const [preset, setPreset] = useState<Duty>();
  const [saves] = useState(() => saveNotice(lastAction));
  const writingForm = useRef(false);

  const panel = useRef<HTMLDivElement>(null);
  const { list, remember } = useListReturn(screen === "list");
  useEffect(() => {
    if (screen === "detail" && tab === "machines") panel.current?.focus({ preventScroll: true });
  }, [screen, tab]);
  const data = directory ?? blank;
  const rows = rosterMembers(data);
  const counts = {
    members: data.members.filter((m) => !isExcluded(m)).length,
    subscriptions: entries(data, data.subscriptions).length,
    machines: data.machines.filter((m) => m.online).length + onlinePhones,
  };
  const [initialDepartments] = useState(() =>
    data.members.map((member) => member.department ?? profiles[member.id]?.department ?? ""),
  );
  const named = [...(extraDepartments ?? []).filter((name) => name.trim()), ...initialDepartments];
  const departments = [...new Set([...initialDepartments, ...named].map((name) => spelled(name, named)))];
  const records: Item[] = data[tab];
  const current = records.find((i) => i.id === selected);
  const hire = data.hiring?.find((q) => q.person.id === selected);
  const waits = useHireState(data, hire);
  // Excluded members stay in the record (an old link still opens their card) but are not listed.
  const aboard: Item[] = tab === "members" ? rows : records;
  const locked = paused || !onChange;
  // Who is not the captain sees everything and changes their own subscriptions only; `closed` is all the rest.
  const guest = !mayChange(data, viewer);
  const closed = locked || guest;
  const shut = (item: Item) => locked || !mayChange(data, viewer, "provider" in item ? item.ownerId : undefined);
  const linkText = useCopy(connectionCopy);
  const issue = linkIssue({ onLive, canLink });
  const visibleProfiles = { ...profiles };
  const confirmed = availableConnections(data);
  for (const m of data.members)
    if (m.kind === "agent" && visibleProfiles[m.id] && !operational(data, m, confirmed)) {
      visibleProfiles[m.id] = { ...visibleProfiles[m.id], task: undefined };
    }
  const needConnection = tab === "members" && !confirmed.length;
  const emptyCrew =
    tab === "members" && screen === "list" && !rows.some((m) => m.kind === "agent");
  const canAdd =
    !!onChange &&
    (!guest || tab === "subscriptions") &&
    ((tab === "members" && !needConnection) || (tab !== "machines" && canStart({ onLive, canLink })));
  const addLabel = needConnection ? words.linkSubscription : tabs[tab].add;
  function addRecord() {
    if (!canAdd || locked) return;
    navigate(needConnection ? "subscriptions" : tab, "", "add");
  }
  // Recommended to whoever may write the crew, once there is a crew to look after, one duty at a time.
  const vacancy =
    tab === "members" && screen === "list" && !closed && !emptyCrew && !query.trim() ? openDuties({ ...data, members: rows, repositoryConnected })[0] : undefined;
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
  /** The host answers with the write it started; the shared contract types that answer as nothing. */
  function write(next: Directory): unknown {
    if (locked) return undefined;
    const synced = {
      ...next,
      members: next.members.map((member) =>
        member.kind === "agent" && member.skills?.length
          ? { ...member, skills: skillIds(member) }
          : member,
      ),
    };
    return onChange?.(synced);
  }
  /** Writes the crew and answers what became of it: `true` kept, `false` refused, nothing when unknown. */
  const change = async (next: Directory, message: string) =>
    locked ? undefined : saves.report(write(next), { saved: message, refused: words.notSaved });
  const changeMoved = (next: Directory, message: string) =>
    saves.follow(write(next), { saved: message, refused: words.notSaved });
  const computers = useComputerMove({ data, change: changeMoved, say: refuse, stay: (text) => lastAction(text, false, true), onLive, canLink, viewer });
  const openCard = cardOf(tab, screen, selected);
  const otherCard = tab !== "members" && (screen === "detail" || screen === "edit") ? selected : undefined;
  const tree = screen === "list" || tab === "members"; // the members' tree stays beside an open card
  function navigate(target: Tab, id = "", mode: Screen = "list", fromHost = false) {
    if (target !== tab && !fromHost) onTab?.(target);
    setPhones(false);
    if (target !== tab) lastAction("");
    setPreset(undefined);
    choose(target);
    select(id);
    setScreen(mode);
    search("");
    saves.clear();
    if (panel.current) panel.current.scrollTop = 0;
    if (cardOf(target, mode, id) !== openCard) onOpenMember?.(cardOf(target, mode, id));
    const other = target !== "members" && (mode === "detail" || mode === "edit") ? id : undefined;
    if (!fromHost && (other !== otherCard || phones)) onOpenCard?.(other);
  }
  /** The phones of the Devices tab have an address of their own, as a card does. */
  function showPhones(shown: boolean) {
    setPhones(shown);
    onOpenCard?.(shown ? PHONES : undefined);
  }
  function go(item: Item) {
    const keep = idOf(item) === tab;
    remember();
    navigate(idOf(item), item.id, "detail");
    if (keep) search(query);
  }
  /** An open card stays where it is while it is written; a form for a new or edited record gives way to the card only
   * once the record is kept, so a refusal leaves what was typed. */
  async function save(next: Directory, item: Item) {
    // A form is sent once: a second click while it is written would be refused and read as "not saved".
    if (locked || (editing && writingForm.current)) return undefined;
    const message = screen === "add" ? words.added + " · " + itemName(item) : words.saved;
    if (!editing) go(item);
    writingForm.current = editing;
    const kept = await change(next, message);
    writingForm.current = false;
    if (editing && kept && canLink && screen === "add" && "kind" in item && item.kind === "agent" && item.subscriptionId) {
      navigate("members");
      return kept;
    }
    if (editing && kept) {
      go(item);
      lastAction(message);
    }
    return kept;
  }
  function back() {
    navigate(tab, current?.id, screen === "edit" ? "detail" : "list");
    search(query);
  }
  // F101: a card that was shown and whose record is gone (a person taken out) gives way to the list.
  const shown = useRef<string>(undefined);
  useEffect(() => {
    if (screen === "detail" && !current && shown.current === selected) navigate(tab);
    shown.current = current?.id;
  });
  // The lists where an agent is dragged: the answer to a drag is seen there.
  const dragLists = tab === "machines" || tab === "subscriptions";
  useEffect(() => {
    // A refusal stays until it is read, and so does where an agent has moved to.
    if (!notice || stays) return;
    const handle = window.setTimeout(() => lastAction(""), 3500);
    return () => window.clearTimeout(handle);
  }, [notice, stays]);
  useEffect(() => {
    if (startAdding) navigate("subscriptions", "", "add");
  }, [startAdding]);
  // U1-2: the host's subtab (address, back and forward) is followed without telling it back.
  useEffect(() => {
    if (!hostTab || startAdding || hostTab === tab || (hostTab !== "members" && !!initialMemberId)) return;
    navigate(hostTab, "", "list", true);
  }, [hostTab]);
  // After the effect above, which shows the list: the card the address names stays.
  useFollowAddress(startAdding ? openCard : initialMemberId, openCard, directory, (id) =>
    navigate("members", id, id ? "detail" : "list"),
  );
  // The same for the card of a subscription or computer; after the effect above, which shows the list.
  useEffect(() => {
    if (!hostTab || hostTab === "members" || startAdding) return;
    if (initialCardId === PHONES) {
      if (phones) return;
      navigate(hostTab, "", "list", true);
      return setPhones(true);
    }
    if (initialCardId === otherCard && !phones) return;
    navigate(hostTab, initialCardId, initialCardId ? "detail" : "list", true);
  }, [hostTab, initialCardId]);

  return (
    <Profiles.Provider value={visibleProfiles}>
      <PeriodLabel.Provider value={periodLabel}>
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
          <Tabs className={styles.tabs} aria-label={words.directory}>
            {(["members", "subscriptions", "machines"] as Tab[]).map((key) => {
              const { title, icon: Icon } = tabs[key];
              return (
                <button
                  type="button"
                  key={key}
                  aria-label={title + " " + counts[key]}
                  aria-pressed={tab === key}
                  aria-description={key === "machines" ? words.online + " · " + counts.machines : undefined}
                  aria-busy={key === "machines" && devicesLoading || undefined}
                  onClick={() => navigate(key)}
                >
                  <Icon />
                  {title + " "}
                  <span>{counts[key]}</span>
                </button>
              );
            })}
          </Tabs>
          {paused && (
            <div role="status" className={styles.paused}>
              {words.paused}
            </div>
          )}
          {tab === "machines" && screen === "list" && phonePanel && (
            <Tabs className={styles.deviceGroups} aria-label={words.devices}>
              <button type="button" aria-pressed={!phones} onClick={() => showPhones(false)}>
                <Monitor /> {words.machines}
              </button>
              <button type="button" aria-pressed={phones} onClick={() => showPhones(true)}>
                <Smartphone /> {words.phones}
              </button>
            </Tabs>
          )}
          {tab === "machines" && phones && phonePanel ? (
            <div className={styles.phones} data-embedded="true">
              {phonePanel}
            </div>
          ) : (
          <div className={styles.columns} data-wide={choosing}>
            <div className={styles.catalog}>
              <div
                className={styles.tools}
                data-computers={tab === "machines" && screen === "list" || undefined}
                data-invite={
                  !!onInvite && tab === "members" && screen === "list" && canAdd && !emptyCrew
                }
              >
                <SearchField label={words.search} value={query} onChange={search} />
                {screen === "list" && (
                  <div className={styles.groupBy}>
                    <Select
                      aria-label={words.groupBy + " · " + (groupings(words)[tab] as Record<string, string>)[groups[tab]]}
                      value={groups[tab]}
                      options={Object.entries(groupings(words)[tab]).map(([key, title]) => ({
                        value: key,
                        label: title,
                      }))}
                      onChange={(value) => group({ ...groups, [tab]: value })}
                    />
                  </div>
                )}
                {tab === "machines" && screen === "list" && machineResources && (
                  <ComputerTotals machines={data.machines} resources={machineResources} />
                )}
                {tab === "members" && onInvite && screen === "list" && (
                  <Button
                    className={styles.invite}
                    disabled={closed}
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
                <ActionLine shown={dragLists} refused={refused} notice={notice} dismiss={() => lastAction("")} />
              )}
              <div className={styles.list} ref={list} key={tab + ":" + groups[tab] + ":" + tree}>
                {screen === "list" && tab === "machines" && machinePanel && (
                  <div className={styles.machinePanel} data-embedded="true">
                    {machinePanel}
                  </div>
                )}
                {vacancy && (
                  <DutyHint
                    duty={vacancy}
                    onHire={() => {
                      navigate("members", "", "add");
                      setPreset(vacancy);
                    }}
                    onDecline={() => void change(declineDuties(data, [vacancy.skill]), words.saved)}
                  />
                )}
                {tree ? (
                  <Roster
                    {...{ confirmed, locked, change, departments, data, tab, go, machineResources, onSignIn, order, sort }}
                    viewer={viewer}
                    onAdd={canStart({ onLive, canLink }) && !locked ? computers.add : undefined}
                    say={refuse}
                    // F98: the captain moves agents from any way in, a phone and the published address too.
                    computers={onChange ? computers : undefined}
                    groupBy={groups[tab]}
                    items={filtered}
                    selected={openCard}
                  />
                ) : tab === "subscriptions" ? (
                  // F100: one row for the records of one subscription, as in the wide list.
                  shownRows(data, filtered).map((row) => {
                    const item = standsFor(row);
                    const open = row.records.find((s) => s.id === current?.id);
                    return (
                      <ItemRow
                        key={row.id}
                        data={data}
                        item={item}
                        records={row.records}
                        go={() => go(open ?? item)}
                        selected={!!open && screen !== "add"}
                      />
                    );
                  })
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
                  <div className={styles.hire + " " + dashedFrame}>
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
              <div ref={panel} tabIndex={-1} className={styles.detail}>
                {!editing && tab !== "members" && (
                  <Back className={styles.back} label={words.back} onClick={back} />
                )}
                {notice && <ActionLine shown refused={refused} notice={notice} dismiss={() => lastAction("")} />}
                {tab === "members" && hire ? (
                  <>
                    <Back className={styles.back} label={words.back} onClick={back} />
                    <div className={styles.approval} role="status">
                      {waits.turning && <LoaderCircle aria-hidden />}
                      {waits.text}
                    </div>
                  </>
                ) : tab === "members" && (screen === "add" || (current && "kind" in current)) ? (
                  <Profile
                    key={selected + ":" + screen + ":" + (preset?.skill ?? "")}
                    preset={screen === "add" ? preset : undefined}
                    repositoryConnected={repositoryConnected}
                    data={data}
                    member={screen === "add" || !current || !("kind" in current) ? undefined : current}
                    {...{ onLive, canLink, memberTools, personTools, memberLife, loadModels, loadRuntime, terminalOpen, onTerminal, onChat, onExclude }}
                    locked={closed}
                    save={save}
                    cancel={back}
                  />
                ) : choosing ? (
                  <Connect onLive={onLive} canLink={canLink} data={data} locked={locked} cancel={back} viewer={viewer} />
                ) : editing && current && !("kind" in current) ? (
                  <Editor
                    key={tab + ":" + screen + ":" + selected}
                    data={data}
                    current={current}
                    locked={shut(current)}
                    cancel={back}
                    save={save}
                  />
                ) : current && !("kind" in current) ? (
                  <>
                  <Detail
                    data={data}
                    item={current}
                    machineResources={machineResources}
                    loadTokens={loadTokens}
                    go={go}
                    locked={shut(current)}
                    onSignIn={"provider" in current && isOwn(data, viewer, current.ownerId) ? onSignIn : undefined}
                    onDeleteSignIn={onDeleteSignIn}
                    deleted={() => navigate("subscriptions")}
                    edit={() => navigate(tab, current.id, "edit")}
                    change={change}
                  />
                  {"online" in current && machineDetail?.(current.id)}
                  </>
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
      </PeriodLabel.Provider>
    </Profiles.Provider>
  );
}
