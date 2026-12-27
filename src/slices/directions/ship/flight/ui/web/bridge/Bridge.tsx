import type { BridgeBody, BridgeVoice, BridgeVoiceSend, Receipt } from "@contract";
import { api } from "#api";
import { LIFE_ENDPOINT } from "../../../../routines/ui/web";
import type { WorldSnapshot } from "../../../../routines/contract/world";
import { ListChecks, MessageSquare, Orbit, Users, SquareTerminal, X, Plus } from "lucide-react";
import { tr } from "./labels";
import { setFlightStatus } from "./pilot/departure";
import { BrandMark, Button, CutFrame, MemberSettingsIcon, Count, ScreenStrip } from "#controls";
import { useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { clampZoom, mountOrbit, startingCamera, type Yard, type CameraPreset, type CrewFactory, type Sailor } from "./orbit";
import HullPicker, { linkedCount, type Navigation } from "./HullPicker";
import { isHumanContact, type Contact, type Transcript } from "./communications";

type Told = (receipt: Receipt) => void;
import type { OrderStep } from "./targeting";
import Dock from "./Dock";
import frame from "../assets/bridge/frame.svg";
import { Mark, Clock, CompactFrame } from "./Console";
import { useConversation } from "./useConversation";
import { availablePreview, unreadCount, type InboxSummary } from "./radioPreview";
import { TeamMap } from "./TeamMap";
import { useVoyage } from "../../../../ark/ui/web";
import type { TeamSource } from "./teamGraph";
import { BridgeControls } from "./BridgeControls";
import { Dialog, type Mode } from "./Dialog";
import styles from "./Bridge.module.css";

const PIN_KEY = "hornhoof.ship.open-roof.v2";
function readPin() {
  try {
    return localStorage.getItem(PIN_KEY) !== "false";
  } catch {
    return true;
  }
}

const emptyMessages: Transcript = [];

/** The scene is mounted once; its name for a screen reader follows the language, which may be chosen later. */
export function nameScene(host: ParentNode | null) {
  host?.querySelector("canvas")?.setAttribute("aria-label", tr("Киль в полёте. Вращение мышью, масштаб колесом, перемещение с Shift."));
}

export function deckCast(contacts: Readonly<Record<string, Contact>>, roster: ReadonlySet<string>) {
  return Object.fromEntries(
    Object.entries(contacts)
      .filter(([id, contact]) => roster.has(id) && !isHumanContact(id, contact))
      .map(([id, { name, avatar, gender, providerMark }]) => [id, { name, portrait: avatar, gender, providerMark }]),
  );
}

export function resolveContact(
  contacts: Readonly<Record<string, Contact>>,
  selected?: string,
  officerId = "mira",
): { leadId?: string; activeId?: string; sender?: Contact } {
  const ids = Object.keys(contacts).filter((id) => !isHumanContact(id, contacts[id]));
  const leadId = contacts[officerId] && !isHumanContact(officerId, contacts[officerId]) ? officerId : ids[0];
  const activeId =
    selected && contacts[selected] && !isHumanContact(selected, contacts[selected]) ? selected : leadId;
  return { leadId, activeId, sender: activeId ? contacts[activeId] : undefined };
}

export function resolveDeckPick(
  contacts: Readonly<Record<string, Contact>>,
  id: string | undefined,
  currentSelected: string | undefined,
  moving = false,
): { controlled?: string; chatId?: string; openChat: boolean; mode: Mode } {
  if (!id) return { controlled: undefined, openChat: false, mode: "hidden" };
  if (!contacts[id] || isHumanContact(id, contacts[id])) {
    return { controlled: id, openChat: false, mode: "hidden" };
  }
  if (!moving && currentSelected === id) {
    return { controlled: id, chatId: id, openChat: true, mode: "chat" };
  }
  return { controlled: id, chatId: id, openChat: false, mode: moving ? "hidden" : "note" };
}

type DeckEvents = Pick<Parameters<typeof mountOrbit>[2], "onTalk" | "onPlace" | "onRoster">;

// The 3D scene is mounted once and keeps the callbacks it was given. These
// stable wrappers read the handlers of the latest render, so a pick, a
// placement, an exit or a roster report after hiring, dismissal or a
// subscription change works on the current contacts without remounting.
// The captain's order goes to the world, which carries it out before what the person had in mind.
const sendOrder = (id: string, steps: OrderStep[]) =>
  api(LIFE_ENDPOINT + "/order", { method: "POST", body: JSON.stringify({ id, steps }) });

export function latestDeckEvents(handlers: { readonly current: DeckEvents }): DeckEvents {
  return {
    onTalk: (id, moving) => handlers.current.onTalk(id, moving),
    onPlace: (id, result) => handlers.current.onPlace(id, result),
    onRoster: (rows) => handlers.current.onRoster(rows),
  };
}

export function dispatchChatReply({
  activeId,
  leadId,
  sender,
  text,
  logs,
  firstOfficerReply,
  agentReply,
  reply,
  told,
}: {
  activeId?: string;
  leadId?: string;
  sender?: Contact;
  text: string;
  logs: Transcript;
  firstOfficerReply?: (text: string, told?: Told) => Promise<string>;
  agentReply?: (id: string, text: string, history: Transcript, told?: Told) => Promise<string> | undefined;
  reply: (input: string) => string | Promise<string>;
  told?: Told;
}): string | Promise<string> {
  // A failure is never an agent's words: the call fails and the dialog keeps what was written.
  const silent = () => Promise.reject(new Error(tr("Нет ответа от сервиса.")));
  if (!activeId || !sender || isHumanContact(activeId, sender)) return silent();
  if (activeId === leadId && firstOfficerReply) return firstOfficerReply(text, told);
  const external = agentReply?.(activeId, text, logs, told);
  if (external) return external;
  if (agentReply) return silent();
  return reply(text);
}

type Props = TeamSource & {
  account?: { name: string; owner: boolean; logout?: () => void };
  agentReply?: (id: string, text: string, history: Transcript, told?: Told) => Promise<string> | undefined;
  loadConversation?: (id: string) => Promise<Transcript>;
  /** The signed-in reader's own inbox. Showing a preview does not acknowledge it. */
  inboxSummary?: InboxSummary;
  onReadConversation?: (agentId: string, throughId: string) => void;
  /** This person does not write to that agent: the private chat has no message field. */
  closedTo?: (agentId: string) => boolean;
  firstOfficer?: { id?: string; action?: ReactNode; reply?: (text: string, told?: Told) => Promise<string>; serial: number; revision?: string; busy?: boolean };
  /** Voice replies in the small chat: the host's components and the way to send a recording to one agent. */
  Body?: BridgeBody;
  voice?: BridgeVoice;
  sendVoice?: BridgeVoiceSend;
  connectSubscription?: () => void;
  name: string;
  yard: Yard;
  navigate: (screen: Navigation) => void;
  activePage?: string;
  leave: () => void;
  intent?: { view: "talk"; id?: string };
  /** Told whose chat stands open over the deck, and that it closed. */
  onChat?: (id: string | undefined) => void;
  motion: boolean;
  contacts: Record<string, Contact>;
  deckContacts?: Record<string, Contact>;
  onTerminal?: (id: string) => void;
  onProfile: (id: string) => void;
  rosterIds: ReadonlySet<string>;
  onRoster: (rows: readonly Sailor[]) => void;
  /** F76: ask the host to remove this crew member (the host confirms, the server decides). */
  onExclude?: (id: string) => void;
  notice: string;
  waitNote?: (agentId: string) => string | undefined;
  crew: CrewFactory;
  paused: boolean;
  setPaused?: (paused: boolean) => void;
  /** The company's seconds, read by the clock alone so that a tick draws nothing else; absent, the bridge counts its own. */
  useElapsedSeconds?: () => number;
  flightStarted?: boolean;
  canPause?: boolean;
  meetingIds?: readonly string[];
  /** The world aboard, as the server last told it. */
  life?: WorldSnapshot;
  channel?: string;
  radio: (paused: boolean) => ReactNode;
  summary: (paused: boolean) => ReactNode;
  reply: (input: string) => string | Promise<string>;
  portrait: string;
};

export default function Bridge({
  name,
  account,
  agentReply,
  closedTo,
  firstOfficer,
  Body,
  voice,
  sendVoice,
  loadConversation,
  inboxSummary,
  onReadConversation,
  teamDirectory,
  teamDepartments,
  connectSubscription,
  yard,
  activePage,
  leave,
  navigate,
  intent,
  onChat,
  motion,
  contacts,
  deckContacts,
  onTerminal,
  onProfile,
  rosterIds,
  onRoster,
  onExclude,
  notice,
  waitNote,
  summary,
  radio,
  portrait,
  reply,
  channel,
  crew,
  paused,
  setPaused,
  useElapsedSeconds,
  flightStarted = true,
  canPause,
  meetingIds,
  life,
}: Props) {
  const count = yard.plan.ids.length;
  const setCount = yard.change;
  const [selected, choose] = useState<string>();
  const [mapOpen, showMap] = useState(false);
  const strip = useContext(ScreenStrip);
  const mapVisible = mapOpen && !!teamDirectory && !activePage && !yard.open && !yard.selection;
  useLayoutEffect(() => {
    if (!mapVisible) showMap(false);
  }, [mapVisible]);
  const [controlled, control] = useState<string>();
  const [guest, setGuest] = useState<string>();
  const [floating, float] = useState(false);
  const [hint, hintAt] = useState("");
  const [mode, show] = useState<Mode>("note");
  const unread = unreadCount(inboxSummary?.unread);
  const incoming = availablePreview(inboxSummary?.latest, contacts);
  const [preset, setPreset] = useState<CameraPreset | null>("iso");
  const [zoom, setZoom] = useState(1);
  const [pinRoof, setPinRoof] = useState(readPin);
  const solar = !pinRoof && yard.plan.ids.includes(18);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [revision, retry] = useState(0);
  const controls = useRef(startingCamera());
  const canvas = useRef<HTMLDivElement>(null);
  const hud = useRef<HTMLDivElement>(null);
  const state = controls.current;
  const { leadId, activeId, sender } = resolveContact(contacts, selected, firstOfficer?.id);
  const people = deckContacts ?? contacts;
  const peopleRef = useRef(people);
  peopleRef.current = people;
  const guestContact = guest ? people[guest] : undefined;
  const conversation = useConversation({
    channel,
    activeId,
    leadId,
    serial: firstOfficer?.serial,
    revision: firstOfficer?.revision,
    visible: !mapVisible && (!activePage || floating) && mode !== "hidden" && !guestContact,
    preview: incoming,
    load: loadConversation,
  });
  // Reset the previous crew before applying a pending chat intent on the same mount.
  // A lazy bridge can receive both the channel and the invitation in its first frame.
  useLayoutEffect(() => {
    choose(leadId);
    setGuest(undefined);
    control(undefined);
    if (location.hash !== "#cabin") show("note");
  }, [channel]);
  // A new direct message can surface on the bridge, but must not replace
  // a conversation being edited, a shipyard operation or a deliberate close.
  const previousPage = useRef(activePage);
  const delivered = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    const returned = !!previousPage.current && !activePage;
    previousPage.current = activePage;
    if (mapVisible || activePage || yard.open || yard.selection || yard.inspection) return;
    const key = incoming && JSON.stringify([channel, incoming.agentId, incoming.id]);
    const fresh = key && key !== delivered.current;
    delivered.current = key;
    if (!returned && (!fresh || mode === "chat" || guestContact)) return;
    const field = hud.current?.querySelector<HTMLTextAreaElement>("aside[data-mode] textarea");
    const busy = field?.value.trim() || field?.readOnly || field?.dataset.held;
    if (incoming && !busy) {
      choose(incoming.agentId);
      setGuest(undefined);
    }
    if (returned || !busy) show("note");
  }, [activePage, channel, incoming?.agentId, incoming?.id, yard.open, yard.selection, yard.inspection, mapVisible]);
  useLayoutEffect(() => {
    state.obscured = !!activePage || mapVisible;
    state.visibilityChanged?.();
  }, [activePage, mapVisible, state]);
  state.yard = yard;
  state.count = count;
  state.motion = motion;
  state.rosterIds = rosterIds;
  state.cast = deckCast(people, rosterIds);

  state.selected = controlled ?? (mode === "chat" ? activeId : undefined);
  const logs = conversation.messages;
  const initial = activeId && activeId === leadId ? notice : "";
  function choosePerson(id: string) {
    showMap(false);
    if (!contacts[id] || isHumanContact(id, contacts[id])) return;
    closeYard.current(false);
    choose(id);
    setGuest(undefined);
    control(id);
    hintAt("");
    setMode("chat");
  }
  function send(text: string, told?: Told) {
    return dispatchChatReply({
      told,
      activeId,
      leadId,
      sender,
      text,
      logs,
      firstOfficerReply: firstOfficer?.reply,
      agentReply,
      reply,
    });
  }
  function pickOnDeck(id?: string, moving = false) {
    const person = id ? peopleRef.current[id] : undefined;
    if (id && person && !moving && isHumanContact(id, person)) {
      closeYard.current(false);
      setGuest(id);
      control(id);
      hintAt("");
      setMode("note");
      return;
    }
    setGuest(undefined);
    const next = resolveDeckPick(contacts, id, state.selected, moving);
    if (next.openChat && next.chatId) {
      choosePerson(next.chatId);
      return;
    }
    control(next.controlled);
    hintAt("");
    if (next.chatId) choose(next.chatId);
    setMode(next.mode);
  }
  function placeResult(id: string, result: "miss" | "move" | "sit" | "occupied" | "outside") {
    if (result === "outside") return pickOnDeck(undefined);
    if (result === "miss" || result === "occupied") {
      hintAt(result === "occupied" ? tr("Место занято") : tr("Здесь нет прохода"));
      return;
    }
    pickOnDeck(id, true);
  }
  useEffect(() => {
    if (!hint) return;
    const timer = window.setTimeout(() => hintAt(""), 4600);
    return () => clearTimeout(timer);
  }, [hint]);
  state.chat = mode === "chat" && !activePage && !mapVisible;
  const talking = state.chat ? activeId : undefined;
  const toldTalking = useRef<string>(undefined);
  useEffect(() => {
    if (toldTalking.current === talking) return;
    toldTalking.current = talking;
    onChat?.(talking);
  }, [talking]);
  state.paused = paused;
  state.life = life;
  setFlightStatus(state, flightStarted);
  state.pinRoof = pinRoof;
  state.solar = solar;
  function setMode(next: Mode) {
    show(next === "note" && state.preset === "rear" ? "hidden" : next);
  }
  // An explicit conversation belongs to its current section. Navigating to
  // another section should never pull the player back to the 3D viewport.
  useLayoutEffect(() => {
    float(false);
  }, [activePage]);
  useLayoutEffect(() => {
    if (intent?.view !== "talk") return;
    if (intent.id && isHumanContact(intent.id, contacts[intent.id])) return;
    const targetId = intent.id && contacts[intent.id] ? intent.id : leadId;
    if (!targetId || isHumanContact(targetId, contacts[targetId])) return;
    choosePerson(targetId);
    float(!!activePage);
  }, [intent]);
  useEffect(() => {
    if (!floating || !activePage || mode !== "chat") return;
    function dismiss() {
      float(false);
      show("hidden");
      control(undefined);
    }
    const outside = (e: PointerEvent) => {
      if (!(e.target instanceof Element) || !e.target.closest('[data-overlay="true"]')) dismiss();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("keydown", escape, true);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("keydown", escape, true);
    };
  }, [activePage, floating, mode]);
  function toggleRoof() {
    showMap(false);
    if (pinRoof) control(undefined);
    setPinRoof(!pinRoof);
    try {
      localStorage.setItem(PIN_KEY, String(!pinRoof));
    } catch {
      /* Session-only in browsers that restrict local storage. */
    }
  }

  function select(view: CameraPreset = state.preset) {
    showMap(false);
    state.closeup = false;
    state.preset = view;
    state.free = false;
    state.reset++;
    state.zoom = 1;
    setPreset(view);
    setZoom(1);
    if (view === "rear" && mode === "note") setMode("hidden");
  }
  function inspectCabin() {
    if (yard.busy) return;
    leave();
    select("iso");
    setCount(1);
    setPinRoof(true);
    setMode("hidden");
    state.closeup = true;
    state.zoom = window.innerWidth < 650 ? 2.56 : 2.19;
    setZoom(state.zoom);
    setPreset(null);
  }
  function changeCount(next: number) {
    if (yard.busy) return;
    leave();
    setCount(next);
    select();
  }
  useEffect(() => {
    if (account) return;
    const update = () => (window.location.hash === "#cabin" ? inspectCabin() : changeCount(linkedCount()));
    window.addEventListener("hashchange", update);
    return () => window.removeEventListener("hashchange", update);
  }, [mode, yard.busy]);
  useEffect(() => {
    if (!account && window.location.hash === "#cabin") inspectCabin();
  }, []);
  useEffect(() => {
    if (!yard.inspection) return;
    setPinRoof(true);
    setMode("hidden");
    control(undefined);
    select("iso");
    state.focusRoom = yard.inspection.id;
    setPreset(null);
  }, [yard.inspection]);
  const started = useRef(yard.busy);
  const closeYard = useRef(yard.toggle);
  closeYard.current = yard.toggle;
  useEffect(() => {
    if (started.current && !yard.busy) hintAt(tr("Стыковка завершена. Проход открыт."));
    started.current = yard.busy;
  }, [yard.busy]);
  useEffect(() => {
    if (yard.open || yard.selection) {
      setMode("hidden");
      control(undefined);
    }
    if (yard.selection) {
      setPinRoof(true);
      select("iso");
    }
  }, [yard.open, !!yard.selection]);
  function changeZoom(step: number) {
    showMap(false);
    state.zoom = clampZoom(state.zoom + step * Math.max(1, Math.round(state.zoom)), count);
    setZoom(state.zoom);
  }
  useLayoutEffect(() => {
    const update = () => {
      const root = hud.current!;
      const full = window.innerWidth >= 1320;
      const scale = full ? window.innerWidth / 1600 : 1;
      root.style.transform = full ? "scale(" + scale + ")" : "";
      root.style.height = window.innerHeight / scale + "px";
      // Keep the message composer inside the visible area above the touch keyboard.
      const viewport = window.visualViewport;
      const keyboard = viewport ? window.innerHeight - viewport.height - viewport.offsetTop : 0;
      const focused = !!root.querySelector('input:not([type="range"]):focus, textarea:focus');
      const short = window.innerHeight < (window.innerWidth < 560 ? 440 : 280);
      const typing = focused && (keyboard > 64 || short);
      root.toggleAttribute("data-keyboard", typing);
      root.toggleAttribute("data-shallow", typing && (viewport?.height ?? window.innerHeight) < 245);
      root.style.setProperty("--visible-height", (viewport?.height ?? window.innerHeight) / scale + "px");
      root.style.setProperty("--keyboard", Math.max(0, keyboard) / scale + "px");
    };
    update();
    window.addEventListener("resize", update);
    window.addEventListener("focusin", update);
    window.addEventListener("focusout", update);
    window.visualViewport?.addEventListener("resize", update);
    window.visualViewport?.addEventListener("scroll", update);
    return () => {
      window.removeEventListener("resize", update);
      window.removeEventListener("focusin", update);
      window.removeEventListener("focusout", update);
      window.visualViewport?.removeEventListener("resize", update);
      window.visualViewport?.removeEventListener("scroll", update);
    };
  }, []);
  useEffect(() => {
    function escape(event: KeyboardEvent) {
      if (event.defaultPrevented || event.key !== "Escape" || state.yard?.open) return;
      if (mapVisible) {
        event.preventDefault();
        showMap(false);
        return;
      }
      closeYard.current(false);
      control(undefined);
      setMode(state.chat ? "note" : "hidden");
    }
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [mapVisible]);
  const deckHandlers = useRef<DeckEvents>(null!);
  deckHandlers.current = {
    onTalk: pickOnDeck,
    onPlace: placeResult,
    onRoster: (rows) => onRoster(rows),
  };
  useEffect(() => {
    const host = canvas.current!;
    try {
      return mountOrbit(host, state, {
        onZoom: setZoom,
        onStatus: setStatus,
        crew,
        onOrder: sendOrder,
        ...latestDeckEvents(deckHandlers),
        onOrbit: () => {
          state.free = true;
          setPreset(null);
        },
      });
    } catch (err) {
      console.error(err);
      setStatus("error");
    }
  }, [state, revision, crew]);
  useEffect(() => nameScene(canvas.current));

  const hasOfficer = Boolean(activeId && sender);
  const canConnectSubscription = Boolean(connectSubscription) && (!account || account.owner);
  const obscuredByForeground = Boolean(
    activePage || meetingIds?.length || yard.open || yard.selection || yard.inspection,
  );
  const { wreck, fromMs } = useVoyage(!!account);
  // The company's clock runs on; this flight counts from where it began, a wrecked one stands.
  const flightSeconds = useElapsedSeconds && (() => {
    const company = useElapsedSeconds();
    return wreck ? wreck.activeMs / 1000 : Math.max(0, company - fromMs / 1000);
  });
  const showConnectCta = !hasOfficer && canConnectSubscription && !obscuredByForeground;
  const showOfflineEmptyCrew =
    !hasOfficer && !canConnectSubscription && !account && mode !== "hidden" && !obscuredByForeground;

  return (
    <main className={styles.page} aria-label="Hornhoof" data-status={status} data-section={activePage} data-map={mapVisible || undefined} data-wreck={wreck ? true : undefined}>
      <Dock yard={yard} paused={paused} />
      <div ref={canvas} className={styles.scenery} />
      <div className={styles.vignette} />
      {/* A screen over the bridge shows the line in a row of its own. */}
      {strip && !activePage && !mapVisible && <div className={styles.strip}>{strip}</div>}
      {wreck && (
        <p className={styles.wreck} role="status">
          {wreck.line}
        </p>
      )}
      {status !== "ready" && (
        <div className={styles.loading} role="status">
          {status === "loading" ? (
            <>
              <Orbit size={26} />
              {tr("Загружаем «{ship}»").replace("{ship}", () => name)}
            </>
          ) : (
            <>
              <span>{tr("Для трёхмерного обзора нужен WebGL 2.")}</span>
              <button
                onClick={() => {
                  setStatus("loading");
                  retry((n) => n + 1);
                }}
              >
                {tr("Повторить")}
              </button>
            </>
          )}
        </div>
      )}
      {mapVisible && (
        <TeamMap
          teamDirectory={teamDirectory}
          teamDepartments={teamDepartments}
          contacts={contacts}
          close={() => showMap(false)}
          motion={motion}
        />
      )}
      <div ref={hud} className={styles.deck}>
        <header className={styles.top}>
          <div className={styles.logo}>
            <BrandMark />
            <span>HORNHOOF</span>
          </div>
          <nav aria-label={tr("Разделы")} onClick={() => showMap(false)}>
            <button
              aria-current={activePage ? undefined : "page"}
              onClick={() => {
                leave();
                yard.toggle(false);
                if (!activePage && !mapVisible) select();
              }}
              title={tr("Вернуться к центру")}
              aria-label={tr("Мостик")}
            >
              <Orbit />
              <span>{tr("Мостик")}</span>
            </button>
            <button
              aria-current={activePage === "tasks" ? "page" : undefined}
              onClick={() => navigate("tasks")}
              aria-label={tr("Задачи")}
            >
              <ListChecks />
              <span>{tr("Задачи")}</span>
            </button>
            <button
              aria-current={activePage === "chat" ? "page" : undefined}
              onClick={() => navigate("chat")}
              aria-label={tr("Центр связи")}
              aria-description={unread ? tr("Непрочитанных сообщений") + " " + unread : undefined}
            >
              <MessageSquare />
              <span>{tr("Центр связи")}</span>
              {unread > 0 && (
                <Count value={unread} className={styles.counter} />
              )}
            </button>
            <button
              aria-current={activePage === "crew" ? "page" : undefined}
              aria-label={tr("Команда")}
              onClick={() => navigate("crew")}
            >
              <Users />
              <span>{tr("Команда")}</span>
            </button>
          </nav>
          <div className={styles.right}>
            <HullPicker account={account} navigate={navigate} name={name} />
          </div>
        </header>
        {guestContact ? (
          <Dialog
            key={"guest:" + guest}
            readOnly
            mode={mapVisible ? "hidden" : mode}
            person={guestContact}
            floating={false}
            greeting={false}
            change={setMode}
            notice=""
            reply={() => tr("Нет ответа от сервиса.")}
            portrait={portrait}
            messages={emptyMessages}
            add={() => undefined}
          />
        ) : activeId && sender ? (
          <Dialog
            key={JSON.stringify([channel, activeId, activeId === leadId ? firstOfficer?.serial : null])}
            mode={mapVisible ? "hidden" : mode}
            person={sender}
            floating={!!activePage && floating && mode === "chat"}
            greeting={activeId === leadId}
            change={(next) => {
              if (floating && activePage && next !== "chat") {
                float(false);
                control(undefined);
                setMode("hidden");
                return;
              }
              setMode(next);
              if (next === "chat") control(activeId);
            }}
            notice={initial}
            waitNote={waitNote?.(activeId)}
            writing={activeId === leadId && firstOfficer?.busy}
            closed={closedTo?.(activeId)}
            reply={send}
            Body={Body}
            agentId={activeId}
            voice={
              voice && sendVoice
                ? { ...voice, send: (file, told) => sendVoice(activeId, file, logs, told) }
                : undefined
            }
            portrait={portrait}
            messages={logs}
            add={conversation.add}
            reading={conversation.reading}
            reread={conversation.reread}
            preview={conversation.preview}
            signal={motion && !paused && !activePage && (incoming?.agentId === activeId
              ? incoming.unread : activeId === leadId && !flightStarted)}
            onRead={onReadConversation && !mapVisible && (!activePage || floating)
              ? (id) => onReadConversation(activeId, id) : undefined}
            tools={
              <div className={styles.personTools}>
                {onTerminal && (
                  <button
                    type="button"
                    onClick={() => onTerminal(activeId)}
                    aria-label={tr("Открыть терминал")}
                    title={tr("Терминал · ") + sender.subscription}
                  >
                    <SquareTerminal size={17} />
                  </button>
                )}
                <button
                  type="button"
                  aria-label={tr("Настройки сотрудника")}
                  title={tr("Настройки · ") + sender.name}
                  onClick={() => {
                    float(false);
                    onProfile(activeId);
                  }}
                >
                  <MemberSettingsIcon className={styles.mark} />
                </button>
                {onExclude && !isHumanContact(activeId, sender) && (
                  <button
                    type="button"
                    aria-label={tr("Исключить из команды")}
                    title={tr("Исключить из команды") + " · " + sender.name}
                    onClick={() => {
                      float(false);
                      onExclude(activeId);
                    }}
                  >
                    <Mark name="hatch" />
                  </button>
                )}
              </div>
            }
            actionBar={
              firstOfficer?.action && activeId === leadId
                ? <div className={styles.chatActions}>{firstOfficer.action}</div>
                : undefined
            }
          />
        ) : showConnectCta ? (
          <Button variant="secondary" className={styles.connectCta} onClick={connectSubscription}>
            <Plus size={16} aria-hidden="true" />
            <span>{tr("Подключить подписку")}</span>
          </Button>
        ) : showOfflineEmptyCrew ? (
          <CutFrame as="section" className={styles.emptyCrew} aria-label={tr("Команда не набрана")}>
            <div className={styles.emptyCrewHead}>
              <strong>{tr("Команда не набрана")}</strong>
              <CutFrame
                as="button"
                type="button"
                className={styles.emptyClose}
                aria-label={tr("Скрыть сообщение")}
                onClick={() => setMode("hidden")}
              >
                <X size={16} />
              </CutFrame>
            </div>
            <p role="status">{notice || tr("Добавьте первого участника или агента на борт.")}</p>
            <div className={styles.emptyCrewActions}>
              {firstOfficer?.action ?? (
                <Button variant="primary" onClick={() => navigate("crew")}>
                  {tr("Пригласить команду")}
                </Button>
              )}
            </div>
          </CutFrame>
        ) : null}
        {hint && (
          <div className={styles.prompt} role="status">
            {hint}
          </div>
        )}
        <img className={styles.upper} alt="" src={frame} />
        <img className={styles.lower} alt="" src={frame} />
        <CompactFrame />
        <div className={styles.radio}>{radio(paused)}</div>
        {/* Its distance never turns back, so a flight counted anew or wrecked gets a clock of its own. */}
        <Clock key={`${fromMs}:${!!wreck}`} state={state} paused={paused} useElapsedSeconds={flightSeconds} canPause={canPause} toggle={setPaused && (() => setPaused(!paused))} />
        <div className={styles.summary}>{summary(paused)}</div>
        <BridgeControls
          mapOpen={mapVisible}
          openMap={teamDirectory && !showConnectCta ? () => {
            yard.toggle(false);
            showMap(!mapVisible);
          } : undefined}
          yardOpen={yard.open}
          busy={yard.busy}
          selecting={!!yard.selection}
          count={count}
          zoom={zoom}
          preset={preset}
          pinRoof={pinRoof}
          select={select}
          toggleRoof={toggleRoof}
          changeZoom={changeZoom}
          openYard={() => {
            showMap(false);
            leave();
            setMode("hidden");
            setPinRoof(true);
            select("iso");
            yard.toggle(!yard.open);
          }}
        />
        {activeId && sender && (
          <button
            className={styles.chat}
            aria-label={tr("Личный чат · ") + sender.name}
            data-unread={!!incoming?.unread && incoming.agentId === activeId && mode !== "chat"}
            title={mode === "chat" && !mapVisible ? tr("Свернуть чат") : tr("Открыть чат")}
            aria-expanded={mode === "chat" && !mapVisible}
            onClick={() => {
              showMap(false);
              yard.toggle(false);
              control(activeId);
              setGuest(undefined);
              setMode(mode === "chat" && !mapVisible ? "note" : "chat");
            }}
          >
            <Mark name="chat" />
            <span className={styles.chatWord}>{tr("Чат")}</span>
          </button>
        )}
      </div>
    </main>
  );
}
