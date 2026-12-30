import Phones, { useOnlinePhones } from "../../slices/shared/phones/ui/web/view";
import { flushSync } from "react-dom";
import { Fragment, useState, useEffect, useMemo, useRef, useCallback } from "react";
import { useCopy, useLocale, useShipLanguage, whyText, whyWords } from "#locale";
import { Button, HeldNotice, LostNotice, Notice, ScreenStrip, Window } from "#controls";
import { listModels, periodLabel, readTokens, useClientVersions, useUsage, useSignIns, sameKind, twinOf, withNoTelemetry, ProviderLink, problem, request } from "../../slices/shared/providers/ui/web";
import { backend } from "./route";
import { firstPanels, knownOf, talkOf, useAddressHost, useAddressStart } from "./hostAddress";
import CanonApproval from "../../slices/shared/canon-approval/ui/web";
import Settings, { config, normalise, startingSettings, UpdateWindow } from "../../slices/shared/settings/ui/web";
import { useQuietStatus } from "../../platform/web/ui/status";
import { words } from "./words";
import Crew, { queueNewMembers, PROVIDER_NAMES, providerId, activeAccount, confirmSubscription, galleryCast, localizeTeam, FirstConnection, savedTeam, saveTeam, inLanguage, profileChanged, startingCrew, renameCaptain, captainOf, connectedAgent, namesById, officer, OFFICER_ID, reachable, keepHidden, withoutSignIns, firstAgentId, officerOf, dismissedIds, goneIds, rosterOf, namedCrew, buildHostContacts, Profiles, useExclusion, capNews, capWait, groupOf, joinedByAccount, keeperOf } from "../../slices/shared/crew/ui/web";
import { fetchDepartments, type Department } from "../../slices/shared/departments/ui/web";
import ProjectTools, {
  type SandboxSnapshot,
} from "../../slices/shared/project-tools/ui/web";
import { portraitUrl } from "../../platform/web/portrait";
import { keepSame, left, pollVisible, randomId } from "#api";
import { type Project } from "./project";
import { currentPurpose } from "./expedition";
import { earnedMaterials, localLedger, openAnsweredBy, phoneText, saveTasks, taskWords } from "../../slices/shared/assignments/ui/web";
import Membership, { AccountEmail, updateProfile, removePerson } from "../../slices/shared/membership/ui/web";
import Machines, { allOffline, fleet, listingInterval, listMachines, revokeMachine } from "../../slices/shared/machines/ui/web";
import ComputerAccess from "../../slices/shared/computer-access/ui/web";
import PublicLink, { ensureAddress } from "../../slices/shared/public-link/ui/web/view";
import Repository, { readRepository } from "../../slices/shared/repository/ui/web/view";
import { PlanCard, officerSeat, officerWords, withOfficer, opensOfficerChat, mission } from "../../slices/shared/first-officer/ui/web";
import { useCompanyClock } from "../../slices/shared/control/ui/web";
import { browserZone } from "../../slices/shared/schedules/ui/web";
import { send } from "../../slices/shared/inbox/ui/web";
import { WorkChat } from "../../slices/shared/team-log/ui/web";
import type {
  Connection,
  Member,
  WorkItem,
  Directory,
  Machine,
  MachineResources,
  ModelOption,
  Receipt,
} from "@contract";
import {
  portraits as sheet,
  type Sailor,
  sampleHash,
  LIFE_ID,
  LIFE_ENDPOINT,
  hasPerson,
  useLife,
  readPendingHullDraft,
} from "./world";
import { Bridge, Sound, Life, Hulls, Ark, Awakening, HullIntegrityBanner, HullPinGate } from "./lazyWorld";
import styles from "./preview.module.css";

import { boardShown, confirmedTitle, hasStarted, isConfirmed, startTitle, overviewShown, boardWords, goalOf, goalRecord as buildGoalRecord, lastTitle, remember, savePurpose, type Purpose } from "../../slices/shared/goals/ui/web";
import Goals, { Overview, hasActivity, type Goal } from "../../slices/shared/goals/ui/web";
import { layOnTerminal } from "./liveTerminal";
import Terminal, { terminalFacts, useLiveTerminal } from "../../slices/shared/terminals/ui/web";
import { useWorkshop } from "./Workshop";
import { afterWizard, guideStep, Intro, opensGuide, shipNameOf, type Profile } from "../../slices/shared/welcome/ui/web";
import Vault from "../../slices/shared/vault/ui/web/view";
import Assignments from "../../slices/shared/assignments/ui/web";
import { read, save } from "#storage";
import { type Panel, windowOf } from "./panel";
import { useWorldPresent, WorldlessNav } from "./shell";
import { saveSettings, shownName } from "./settingsSave";
import { showTitle } from "./title";
import { useCentreGroups } from "./centreGroups";
import { useCommsHost } from "./delivery";
import { bridgeBody, bridgeVoice, voiceTo } from "./bridgeVoice";
import { loadChatOf } from "./officerChat";
import { useShownPlan } from "../../slices/shared/plan-start/ui/web";
import { MemberTools } from "./MemberTools";
import { teamDepartmentsOf, teamDirectoryOf } from "./teamMap";
import { afterSignIn, endsFirstRun, newcomerOf, renewedProfile, repeatSignIn, withNewcomer, type Pending } from "./signInAgain";
import { MessengerLinks } from "./services";
import { TelegramNick } from "../../slices/shared/telegram/ui/web";
import { TerminalPage, useSetupTerminal, signInFor, ownAccount } from "./TerminalPage";

type Intent = { view: "talk"; id?: string };

const portraits = portraitUrl(sheet);
const pictures: Record<string, string> = {
  tech: "0% 0%",
  diner: "50% 0%",
  engineer: "100% 0%",
  cook: "50% 50%",
  botanist: "100% 50%",
};

/** What the crew screen asks the provider of a subscription, and how a sign-in leaves its computer. */
const loadRuntime = (_: Connection, id: string, signal: AbortSignal) => terminalFacts(id, signal);
const loadModels = (account: Connection, signal: AbortSignal): Promise<ModelOption[]> =>
  listModels(backend(account.machineId), account, signal);
const loadTokens = (account: Connection, signal: AbortSignal) => readTokens(backend(account.machineId), account, signal);
/** `delete` removes the profile; `sign-out` keeps it, so the history of its conversations stays. */
const leaveProfile = (account: Connection, action: "delete" | "sign-out" = "delete") =>
  request(backend(account.machineId) + "/profiles", { action, id: account.profileId });

export default function Preview({ server, logout }: { server?: Project; logout?: () => void }) {
  const { language } = useLocale();
  useShipLanguage(server?.crew()?.locale);
  const t = {
    ...useCopy(words),
    ...useCopy(officerWords),
    ...useCopy(boardWords),
    ...useCopy(taskWords),
  };
  const owner = !server || server.owner;
  const hosted = !!server;
  const canLink = !!server?.owner;
  // An invited person signs in and moves their own subscriptions, and reads the figures of all.
  const invited = !!server?.session.user && !server.owner;
  const signsIn = canLink || invited;
  const artOnly = !server && sampleHash(location.hash);
  const [saved] = useState(() => server?.goal());
  const [settings, configure] = useState(() =>
    startingSettings(config(), !!server, { saved: saved?.name, pendingHull: readPendingHullDraft()?.shipName }),
  );
  useEffect(() => showTitle(document, settings.name), [settings.name]);
  const [started, markStarted] = useState(() => hasStarted(saved, !!server, artOnly, !!read("started")));
  const [confirmed, markConfirmed] = useState(() => isConfirmed(saved));
  const [pending, setPending] = useState<Pending>();
  const shownSignIn = useRef(pending);
  shownSignIn.current = pending;
  const [publicUrl, setPublicUrl] = useState<string>();
  const [feedback, inform] = useState("");
  const [ledger, collect] = useState(localLedger);
  const [, sync] = useState(0);
  const [roster, onRoster] = useState<readonly Sailor[]>([]);
  const [members, team] = useState(() =>
    startingCrew(!!server, artOnly, {
      project: () => namedCrew(server!.crew(), server!.session, language),
      gallery: () => galleryCast(language),
      saved: savedTeam,
    }),
  );
  const [remotes, setRemotes] = useState<Machine[]>();
  const [machineResources, setResources] = useState<Record<string, MachineResources>>();
  const receiveResources = useCallback((next: Record<string, MachineResources>) => {
    setResources(keepSame<Record<string, MachineResources> | undefined>(next));
  }, []);
  const install = useCallback((nodes: Machine[]) => {
    setRemotes(keepSame<Machine[] | undefined>(nodes));
  }, []);

  const directory = useMemo(() => {
    const localized = localizeTeam(members, language);
    if (!server?.session.user) return localized;
    return reachable(localized, remotes);
  }, [server, language, members, remotes]);
  const [purpose, update] = useState(() =>
    currentPurpose(server, startTitle(!!server, saved, lastTitle)),
  );
  const start = useAddressStart(members, purpose.tasks);
  const [stack, setPanels] = useState<Panel[]>(() =>
    firstPanels(start, opensGuide(owner, started, location.hash), !!server && location.hash === "#canon"),
  );
  // Without a world the home is the Tasks tab: when nothing else is open, Tasks is.
  const world = useWorldPresent();
  const panels: Panel[] = world === false && stack.length === 0 ? ["tasks"] : stack;
  const panel = panels.at(-1);
  const listingMachines = panel === "crew" || panel === "add";
  // F100: records already there that turn out to be of one account become one row. Nobody asked for this write, so it
  // is made of the stored crew and shown at once: what is changed meanwhile builds on it. During another write, and
  // after a refusal, the next reading tries again.
  // A threshold is read on every panel, its reaching is told to the captain; the rest only where the figures are shown.
  const rosterDirectory = useSignIns(useUsage(directory, signsIn, backend, panel === "crew"), canLink && panel === "crew", backend, (accountOf) => {
    const crew = server?.crew();
    if (!crew || paused || !canLink || server!.busy) return;
    const subscriptions = joinedByAccount(crew.subscriptions, accountOf);
    if (!subscriptions) return;
    const data = { ...crew, subscriptions };
    team(namedCrew(data, server!.session, reload.current.language));
    void saveTeam(server, data, true);
  });
  // A local viewer's previous trip must never seed a new hosted ship.
  const inFlight = artOnly || (started && confirmed && !!purpose.title.trim());
  const clock = useCompanyClock({ hosted, owner, initialElapsed: 0, started: inFlight });
  const paused = clock.paused;
  const [dismissed] = useState<readonly string[]>(() => {
    return dismissedIds(read("dismissed"));
  });
  // Who is no longer aboard: excluded on the server (F76, every device) or gone through the 3D airlock of an earlier version.
  const gone = useMemo(() => goneIds(directory, dismissed), [directory, dismissed]);
  const [working, setWorking] = useState(false);
  const [hullGateOpen, setHullGateOpen] = useState(false);
  const [profileId, openProfile] = useState<string | undefined>(start?.profileId);
  const [phoneDraft, setPhoneDraft] = useState<string>();
  const [terminalId, openTerminal] = useState(
    () => start?.terminalId ?? firstAgentId(members),
  );
  // F76: the terminal returns to where it was opened from; the card stays mounted under it.
  const [terminalFrom, setTerminalFrom] = useState<"chat" | "profile" | "messenger" | "setup">(start?.terminalFrom ?? "chat");
  const [intent, dispatch] = useState<Intent | undefined>(() => talkOf(start));
  const setup = useSetupTerminal({
    canLink, paused, reachable: (id) => connectedAgent(directory, id) !== undefined, panel, terminalId, terminalFrom,
    open: openAgentTerminal, setPanels: (update) => setPanels((stack) => update(stack) as Panel[]),
  });
  const [workId, selectWorkId] = useState(start?.workId);
  const rosterIds = useMemo(() => rosterOf(directory, gone), [directory, gone]);
  const groups = useCentreGroups(!!server?.session.user, start?.groupId, [...rosterIds, ...(server?.session.members ?? []).map((m) => m.id)].join());
  const [workOpened, mountChat] = useState(false);
  // F76: a chat once shown stays mounted under the terminal and other screens, so its typed text survives.
  if (panel === "chat" && !workOpened) mountChat(true);
  // Success is a quiet status kept apart from errors; it clears itself and on navigation.
  const [status, announce] = useQuietStatus(panel ?? "");
  // Remembered across reloads in the host's storage (like «started»): the officer's first chat is opened once, not at every entry.
  const prompted = useRef(read("officerPrompted") === true);
  const planWords = useCopy(mission);
  const mailAt = useRef<string>(undefined);

  const go = (page: Panel) => {
    setPanels((old) => (old.at(-1) === page ? old : [...old, page]));
  };
  const back = () => setPanels((stack) => stack.slice(0, -1));
  // The window under an open terminal: only the crew card stays mounted there, so its draft survives (F76).
  // A chat opened from a card leaves the card mounted too, so back finds it as it was.
  const overCard = (panel === "terminal" || panel === "chat") && panels.at(-2) === "crew";
  const shownPanel = overCard ? "crew" : panel === "terminal" ? undefined : panel;
  const close = () => {
    setPanels([]);
    setPending(undefined);
    setPhoneDraft(undefined);
    if (location.hash === "#welcome") history.replaceState(null, "", location.pathname);
  };
  const talk = (next: Intent) => {
    if (panel === "terminal") back();
    dispatch(next);
  };
  const [departments, setDepartments] = useState<readonly Department[]>([]);
  const departmentNames = useMemo(() => departments.map((d) => d.name), [departments]);
  const teamDirectory = useMemo(() => teamDirectoryOf(directory), [directory]);
  const teamDepartments = useMemo(() => teamDepartmentsOf(departments), [departments]);
  const [repositoryConnected, setRepositoryConnected] = useState(false);
  useEffect(() => {
    if (!server || !owner) return;
    const ctrl = new AbortController();
    // No repository named yet is an answer of `{}`: the sign stays off.
    void readRepository(ctrl.signal)
      .then((record) => {
        if (!ctrl.signal.aborted) setRepositoryConnected(!!record.url);
      })
      .catch(() => {});
    return () => ctrl.abort();
  }, [server, owner, shownPanel]);
  useEffect(() => {
    if (!server || !owner) return;
    const ctrl = new AbortController();
    void fetchDepartments(ctrl.signal)
      .then((state) => {
        if (!ctrl.signal.aborted) setDepartments(state.departments);
      })
      .catch(() => {
        // Keep the last loaded department names on transient failure.
      });
    return () => ctrl.abort();
  }, [server, shownPanel, confirmed]);
  const mira = officerOf(directory);
  const officerId = mira?.id ?? OFFICER_ID;
  const subscription = activeAccount(directory, mira);
  const connected = !!subscription;

  const activeBoard = boardShown(purpose, confirmed);
  const label = activeBoard.label || t.dashboard;
  const liveTerminal = useLiveTerminal(directory, terminalId, panel === "terminal" && canLink);
  const clientsShown = panel === "terminal" && !!ownAccount(directory, terminalId, canLink);
  const clientVersions = useClientVersions(backend("local"), clientsShown);
  const items = purpose.tasks;
  const hostedWorld = !!server && world === true;
  const life = useLife(hostedWorld && (!panel || panel === "crew"), hostedWorld);
  const crewNames = useMemo(
    () => namesById(directory),
    [directory],
  );
  const { bar, receive, ...yard } = useWorkshop(
    paused || panel === "start", !settings.motion,
    earnedMaterials(ledger),
    t.taskHint,
    server,
    crewNames,
    life.scene,
  );
  const addressAct = { setPanels, openProfile, openTerminal, setTerminalFrom, selectWorkId, dispatch };
  const address = useAddressHost(start, { stack, profileId, terminalId, terminalFrom, workId }, knownOf(directory, items, gone), addressAct, groups);
  const deviceListOpen = listingMachines && address.crew.tab === "machines";
  const onlinePhones = useOnlinePhones(!!server?.session.user && listingMachines && !paused);
  useEffect(() => {
    if (!server?.session.user || deviceListOpen) return;
    return pollVisible(listingInterval(listingMachines), async (signal) => {
      try {
        const nodes = await listMachines(signal, receiveResources);
        if (!signal.aborted) install(nodes);
      } catch {
        if (!left(signal)) setRemotes(allOffline);
      }
    });
  }, [install, listingMachines, receiveResources, deviceListOpen, server]);

  // F54/P3: the officer's seat — aboard, empty (a skipped welcome) or gone (never brought back).
  const seat = officerSeat(directory, gone);
  useEffect(() => {
    // F54/P3: the first run opens the officer's chat at once; what the officer says first is the server's letter.
    if (opensOfficerChat({ confirmed, started, prompted: prompted.current, panelOpen: !!panel, officer: seat === "present" })) {
      prompted.current = true;
      save("officerPrompted", true);
      dispatch({ view: "talk", id: officerId });
    }
  }, [started, confirmed, panel, seat]);
  const { contacts, bridgeContacts, workingIds } = buildHostContacts({
    directory,
    roster,
    items,
    dismissed: gone,
    labels: { off: t.off, away: t.away, board: t.board },
    artOnly,
    fallbackPortrait: artOnly ? { sheet: portraits, pictures } : undefined,
    faces: life.scene?.faces,
  });
  const exclusion = useExclusion({
    directory,
    owner,
    server,
    excluded: (id) => {
      if (panel === "terminal" && terminalId === id) back();
    },
    person: canLink
      ? { working: workingIds, answersFor: (id) => openAnsweredBy(directory, items, id), signOut: leaveProfile, disconnect: revokeMachine, save: rewriteCrew, remove: removePerson }
      : undefined,
  });
  const project: Goal = goalOf(purpose, confirmed, directory.members);
  const sandboxSnapshot: SandboxSnapshot = useMemo(() => {
    const subgoals = project.subgoals ?? [];
    const subgoalById = new Map(subgoals.map((g) => [g.id, g.title]));
    return {
      goalTitle: project.title,
      subgoals: subgoals.map((g) => g.title),
      tasks: project.tasks.map((task) => ({
        title: task.title,
        status: task.status,
        owners: task.ownerIds.map((id) => crewNames[id] ?? id),
        subgoal: task.goalId ? subgoalById.get(task.goalId) : undefined,
        resultText: task.output?.text,
      })),
    };
  }, [project, crewNames]);
  const showOverview = overviewShown(activeBoard, hasActivity(project));
  const shown = useRef(language);
  const recorded = !!server?.crew();
  useEffect(() => {
    const picked = shown.current !== language;
    shown.current = language;
    const told = owner ? inLanguage(server?.crew(), language, picked, browserZone()) : undefined;
    if (!told) return;
    const data = keepHidden(server?.crew(), told);
    team((crew) => ({ ...crew, locale: told.locale, timeZone: told.timeZone }));
    void saveTeam(server, data);
    // Also when the record appears: the first one is written by the start, after the language was chosen.
  }, [server, owner, language, recorded]);
  const reload = useRef({ receive, language });
  reload.current = { receive, language };
  useEffect(() => {
    // The card under an open terminal or talk keeps its member (F76).
    if (panel !== "crew" && !overCard) openProfile(undefined);
  }, [panel, panels]);
  useEffect(
    () =>
      server?.watch((changed, error) => {
        if (error) inform(error);
        sync((n) => n + 1);
        if (changed.crew) team(namedCrew(server.crew(), server.session, reload.current.language));
        if (changed.goals || changed.assignments) {
          const next = server.goal();
          update(currentPurpose(server, ""));
          markConfirmed(!!next?.confirmed);
          // Another window may have been through the start: without this the flight's clock stands here until a reload.
          if (hasStarted(next, true, false, false)) markStarted(true);
          configure((old) => ({ ...old, name: next?.name ?? old.name }));
        }
        if (changed.shipyard || changed.decor) reload.current.receive();
      }),
    [server],
  );

  const publicLink = server?.session.user ? <PublicLink onUrl={setPublicUrl} member={!canLink} /> : undefined;
  const goalRecord = (next: Purpose, name = settings.name, done = started) =>
    buildGoalRecord(next, name, done, confirmed);
  function editItems(tasks: WorkItem[]) {
    return saveTasks({ server, purpose, tasks, update, remember, collect });
  }
  function updateTeam(input: Directory) {
    if (paused) return;
    const next = canLink ? queueNewMembers(directory, input) : input;
    const data = keepHidden(server?.crew(), withNoTelemetry(next));
    if (next !== input) return commitDirectory(data);
    team(data);
    return saveTeam(server, data).then((kept) => {
      // An agent moved to another department: the server's groups are others now.
      if (kept) groups.reread();
      return kept;
    });
  }
  /** The crew to show once it is written: as the server stored it, which may differ from what was sent. */
  const stored = (sent: Directory) => (server ? namedCrew(server.crew(), server.session, language) : sent);
  async function commitDirectory(next: Directory) {
    if (paused || !canLink) return false;
    const data = keepHidden(server?.crew(), withNoTelemetry(next));
    const kept = await saveTeam(server, data);
    if (kept) team(stored(data));
    return kept;
  }
  /** F101: what leaves the stored crew itself, where nothing is hidden: `keepHidden` would bring it back. */
  async function rewriteCrew(change: (crew: Directory) => Directory) {
    const crew = server?.crew();
    if (!crew || paused || !canLink) return false;
    const data = change(crew);
    const kept = await saveTeam(server, data);
    if (kept) team(stored(data));
    return kept;
  }
  const hiringTeam = useRef(directory);
  hiringTeam.current = directory;
  function openTaskPhone(task: WorkItem) {
    if (!canLink) return;
    const text = phoneText(task);
    if (!text) return;
    setPhoneDraft(text);
    go("phone");
  }
  function discuss() {
    if (!connected) {
      go("add");
      return;
    }
    talk({ view: "talk", id: officerId });
  }
  function live(_provider: string, form: Directory, account: Connection, target?: string) {
    if (paused) return inform(t.paused);
    if (!providerId(account.provider)) {
      inform(t.unavailable);
      return;
    }
    setPending({ account, target, newcomer: newcomerOf(directory, form, target), embedded: panel === "start" });
    if (panel !== "start") go("provider");
  }
  function signInAgain(account: Connection) {
    const again = repeatSignIn(account, signsIn);
    if (!again) return;
    setPending(again);
    go("provider");
  }
  async function saveProfile(value: Profile) {
    if (server) {
      const user = server.session.user!;
      if (profileChanged(user, value)) {
        await server.changeSession(() => updateProfile({ name: value.name, email: value.email }));
      }
      const crew = keepHidden(server.crew(), namedCrew(server.crew(), server.session, language));
      await server.start({ goal: goalRecord(currentPurpose(server, purpose.title), value.ship), crew });
      team(stored(crew));
    } else
      updateTeam(renameCaptain(directory, value.name));
    configure((old) => ({ ...old, name: value.ship }));
    save("settings", { ...settings, name: value.ship });
  }
  /** `true`: the crew is written. */
  async function finish(data: Directory, ask: boolean) {
    if (working) return false;
    setWorking(true);
    inform("");
    // A skipped welcome keeps a captain-only crew: seat the officer once (no subscription), never a gone one.
    const crew = keepHidden(server?.crew(), withOfficer(data, dismissed, () => officer(language, data)));
    // One decision for where the wizard ends: a connected subscription does not bring back an officer who is gone.
    const next = afterWizard({ connected: ask, officer: officerSeat(crew, goneIds(crew, dismissed)) });
    try {
      if (server) {
        await server.start({
          crew,
          goal: goalRecord(purpose, settings.name, true),
          ...(!server.work() ? { work: server.assignments(purpose) } : {}),
        });
      } else {
        save("directory", crew);
        save("started", true);
      }
      team(stored(crew));
      markStarted(true);
      close();
      if (next === "officer") {
        if (!confirmed) {
          prompted.current = true;
          save("officerPrompted", true);
        }
        dispatch({ view: "talk", id: officerId });
      }
      return true;
    } catch {
      inform(t.failed);
      return false;
    } finally {
      setWorking(false);
    }
  }
  /** `false`: the crew was not written, so the sign-in's window lets the person choose the profile again. */
  function linked(profileId: string) {
    if (!pending) return;
    const close = () => {
      setPending(undefined);
      back();
    };
    const open = () => shownSignIn.current === pending;
    return afterSignIn(pending, profileId, close, async () => {
      // F100: the same account as a record that is there joins it instead of standing beside it.
      if (!sameKind(hiringTeam.current, pending.account).length) return connect(pending, profileId, open);
      const twin = await twinOf(hiringTeam.current, pending.account, profileId, backend);
      if (!twin) return connect(pending, profileId, open);
      // Signed in there already: that record takes the fresh sign-in and nothing else. Once it is written, the old
      // one is signed out, so it takes no place; deleting it would take its conversations' history with it.
      if (twin.machineId === pending.account.machineId) {
        const written = await connect({ ...pending, account: twin }, profileId, open);
        if (written) void leaveProfile(twin, "sign-out").catch((error) => inform(problem(error)));
        return written;
      }
      const { name, cap, enabled } = twin;
      const account = { ...pending.account, name, cap, enabled, group: groupOf(twin) };
      return connect({ ...pending, account }, profileId, open);
    });
  }
  /** The person may leave the form while other computers are asked for a twin: the record is written, their new place stays. */
  async function connect(pending: Pending, profileId: string, open: () => boolean) {
    const crew = hiringTeam.current;
    const linked = confirmSubscription(withNewcomer(crew, pending), pending.account, profileId, language, pending.target, gone);
    if (endsFirstRun(pending, linked.bind, canLink)) return finish(queueNewMembers(crew, linked.directory), linked.bind);
    // Nothing is written during a pause: the sign-in's window stays, and says so.
    if (paused) {
      inform(t.paused);
      return false;
    }
    const written = updateTeam(linked.directory);
    if (open()) {
      setPending(undefined);
      setPanels(["crew"]);
    }
    return written;
  }
  const provider = pending && (
    <ProviderLink
      embedded={pending.embedded}
      endpoint={backend(pending.account.machineId)}
      computer={pending.account.machineId === "local" ? undefined : directory.machines.find((m) => m.id === pending.account.machineId)?.name}
      provider={PROVIDER_NAMES[providerId(pending.account.provider)!]}
      name={pending.account.name}
      profileId={renewedProfile(pending)}
      onConnected={async (id, note) => {
        if ((await linked(id)) === false) throw Error(t.paused);
        if (note) announce(note);
      }}
      onLocalModel={() => setPending({ ...pending, account: { ...pending.account, provider: "Local model" } })}
      onCancel={() => {
        setPending(undefined);
        if (!pending.embedded) back();
      }}
    />
  );
  /** What a letter to the agent waits for, when the agent cannot be asked as things stand. */
  const waitsFor = (id: string) => {
    const member = directory.members.find((m) => m.id === id && m.kind === "agent");
    if (!member) return undefined;
    const account = directory.subscriptions.find((s) => s.id === member.subscriptionId);
    if (!account?.enabled) return whyWords[language].no_subscription;
    const machine = member.machineId || account.machineId;
    if (machine && !directory.machines.find((m) => m.id === machine)?.online) return whyWords[language].away;
  };

  // Why the captain's letter waits: the crew's limit first, else what the server saw of the last turn.
  const waitNote = (id: string) => {
    const known = capWait(rosterDirectory, id, language) ?? waitsFor(id);
    // Else what the client or the provider said, before the ship's own words for the code.
    const waits = comms.why?.[id];
    const code = waits && (whyText(whyWords[language], waits.why) ?? whyWords[language].unknown);
    const note = known ?? waits?.said ?? code;
    // Word for word what stands on top is not said twice: empty, so nobody is shown typing either.
    return stopped && note === stopped ? "" : note;
  };
  // A threshold reached stands on every screen as long as the work does; all work stopped says only that.
  const stopped = paused ? t.halted : capNews(rosterDirectory, language);
  // A reset memory starts a new talk.
  const resetVersion = directory.members.filter((m) => m.memoryResetAt).map((m) => m.id + "-" + m.memoryResetAt).join(".");
  const chatRef = useRef({ directory, signedIn: !!server?.session.user });
  chatRef.current = { directory, signedIn: !!server?.session.user };
  const loadConversation = useCallback((id: string) => loadChatOf(id, chatRef.current.directory, chatRef.current.signedIn), []);

  // The plan the officer showed last, to read at any time; it leaves once it is started.
  const [card, setCard] = useState<{ id: string; block: string; open: boolean }>();
  const actions = card ? (
      <div className={styles.discussion}>
        <Button variant="primary" onClick={() => setCard({ ...card, open: true })}>
          {planWords.review}
        </Button>
      </div>
    ) : undefined;
  const renderMemberTools = useCallback(
    (member: Member) =>
      member.kind === "agent" && !member.excluded ? (
        <MemberTools
          member={member}
          paused={paused}
          server={!!server}
          revision={server?.session.user ? mailAt.current : undefined}
        />
      ) : null,
    [paused, server],
  );
  const renderMemberLife = useCallback(
    (member: Member) =>
      member.kind === "agent" && (life.scene?.version
        ? owner || server?.session.user?.id === member.id
        : hasPerson(life.snapshot, member.id)) ? (
        <Life
          id={LIFE_ID}
          aboard={!!life.scene?.version}
          endpoint={LIFE_ENDPOINT}
          life={life.snapshot}
          memberId={member.id}
          directory={directory}
        />
      ) : null,
    [life.snapshot, life.scene?.version, directory, owner, server?.session.user?.id],
  );
  // The same words after a broken send are the same letter; once it is taken, they are a new one.
  const unsent = useRef(new Map<string, string>());
  const sendChat = (id: string, text: string, _log: unknown, told?: (receipt: Receipt) => void) => {
    const key = id + "\0" + text;
    const letter = unsent.current.get(key) ?? randomId();
    unsent.current.set(key, letter);
    return send([id], text, letter).then(() => {
      unsent.current.delete(key);
      // In the box, not at the agent yet: the clock.
      told?.("deferred");
      return "";
    });
  };
  const comms = useCommsHost({ canLink, server, mira, workId, bridgeContacts, groups, selectWorkId, sendChat, actions,
    paused, connect: address.connect });
  mailAt.current = comms.latest?.id;
  // A letter held for its owner's action opens that agent's console, once while it asks.
  const asking = Object.entries(comms.why ?? {}).flatMap(([id, { why }]) => (why === "sign_in" || why === "question" ? [id] : [])).join();
  useEffect(() => {
    for (const id of asking.split(",").filter(Boolean)) setup.request(id);
  }, [asking]);
  // A plan opens by itself once; after that, over reloads too, by the button.
  const plan = useShownPlan(officerId, canLink);
  useEffect(() => {
    const open = !!plan && read("planShown") !== plan.id;
    if (open) save("planShown", plan.id);
    setCard(plan && { ...plan, open });
  }, [plan?.id]);
  function openChat(chat: { kind: "direct" | "group"; id: string }) {
    // Named anew: a narrow chat left on its list shows the talk again.
    flushSync(() => selectWorkId(undefined));
    comms.workChat.onSelectThread(chat);
    go("chat");
  }
  const openAgentChat = (id: string) => openChat({ kind: "direct", id });
  function openAgentTerminal(id: string, from: typeof terminalFrom) {
    openTerminal(id);
    setTerminalFrom(from);
    go("terminal");
  }
  /** A section chosen on the bridge or in the worldless row: what was open over it closes. */
  function navigate(page: Panel) {
    openProfile(undefined);
    setPhoneDraft(undefined);
    yard.toggle(false);
    setPanels([page]);
  }
  const showGuide = panel === "start";
  const first = server?.session.user ?? captainOf(directory);
  const [step] = useState<1 | 3>(() => guideStep(saved?.onboarded, server?.session.user, location.hash));
  const initialProfile: Profile = {
    ship: settings.name,
    name: first?.name ?? "",
    email: server?.session.user?.email ?? "",
  };
  return (
    <ScreenStrip.Provider value={stopped && !showGuide ? <HeldNotice text={stopped} /> : null}>
      {server && world === true && (
        <HullPinGate
          enabled={owner}
          owner={owner}
          paused={paused}
          onResume={clock.canControl ? () => clock.request(false) : undefined}
          finalizeRequired={!server.goal()}
          checkName={(typed) => normalise({ name: typed, motion: true })?.name}
          onBlockingChange={setHullGateOpen}
          onPinned={async (_state, shipName) => {
            if (server.goal()) return;
            const nextName = shipNameOf(shipName, settings.name);
            const crew = keepHidden(server.crew(), namedCrew(directory, server.session, language));
            try {
              await server.start({ crew, goal: goalRecord(purpose, nextName, false), work: server.assignments(purpose) }, true);
            } catch (error) {
              // Another window made the project first: it is read back by now, and that is what was wanted.
              if (server.goal()) return;
              throw error;
            }
            team(stored(crew));
            if (nextName !== settings.name) {
              configure((old) => ({ ...old, name: nextName }));
              save("settings", { ...settings, name: nextName });
            }
          }}
        />
      )}
      {server && world === true && (
        <HullIntegrityBanner
          enabled
          hidden={panel === "hulls" || hullGateOpen}
          onOpen={() => go("hulls")}
        />
      )}
      {world === false ? (
        <WorldlessNav
          className={styles.worldlessNav}
          page={panel}
          go={navigate}
          labels={{ tasks: t.tasks, chat: t.chat, crew: t.crew, settings: t.settings }}
          unread={comms.unread}
        />
      ) : world === undefined ? null : (
      <Bridge
        connectSubscription={!connected && canLink ? () => go("add") : undefined}
        account={
          server?.session.user ? { name: server.session.user.name, owner, logout } : undefined
        }
        firstOfficer={{ id: officerId, action: actions, busy: comms.workChat.writing?.includes(officerId) }}
        loadConversation={loadConversation}
        agentReply={comms.reply}
        yard={yard}
        {...comms.bridge}
        waitNote={waitNote}
        name={shownName(settings.name, t.unnamed)}
        channel={resetVersion ? server?.session.user?.id + ":" + resetVersion : server?.session.user?.id}
        portrait=""
        teamDirectory={teamDirectory}
        teamDepartments={teamDepartments}
        life={life.snapshot}
        scene={life.scene}
        sceneCovered={!!panel}
        paused={clock.paused}
        setPaused={owner ? clock.request : undefined}
        flightStarted={inFlight}
        useElapsedSeconds={clock.useSeconds}
        canPause={inFlight && clock.canControl}
        Body={server?.session.user ? bridgeBody : undefined}
        voice={canLink && server?.session.user ? bridgeVoice : undefined}
        sendVoice={voiceTo({ reply: comms.reply })}
        onProfile={(id) => {
          openProfile(id);
          setPanels(["crew"]);
        }}
        onTerminal={owner ? (id) => openAgentTerminal(id, "chat") : undefined}
        contacts={bridgeContacts}
        rosterIds={rosterIds}
        onRoster={onRoster}
        onExclude={owner && server ? exclusion.request : undefined}
        activePage={
          yard.open
            ? "yard"
            : panel === "add"
              ? "crew"
              : panel === "phone"
                ? "tasks"
                : panel && ["crew", "chat", "dashboard", "tasks", "vault", "hulls", "ark", "awakening", "terminal", "invite"].includes(panel)
                  ? panel
                  : undefined
        }
        navigate={navigate}
        leave={close}
        intent={intent}
        onChat={address.onChat}
        motion={settings.motion && directory.gameMode !== false}
        still={directory.gameMode === false}
        notice=""
        summary={() => (
          <Goals
            goal={project}
            board={activeBoard}
            paused={paused}
            onDiscuss={owner ? discuss : undefined}
            onOverview={showOverview ? () => {
              yard.toggle(false);
              setPanels(["dashboard"]);
            } : undefined}
          />
        )}
        radio={() => <Sound paused={paused} />}
      />
      )}
      {clock.dialog}
      {workOpened && (
        <div hidden={panel !== "chat"}>
          <Window title={t.chat} onClose={() => { if (panel === "chat") close(); }} back={panel === "chat" && overCard ? back : undefined}>
            <WorkChat
              key={comms.key}
              visible={panel === "chat"}
              contacts={bridgeContacts}
              profiles={contacts}
              onTerminal={owner ? (id) => openAgentTerminal(id, "messenger") : undefined}
              onProfile={(id) => { openProfile(id); go("crew"); }}
              onExclude={owner && server ? exclusion.request : undefined}
              onConnect={owner ? () => go("add") : undefined}
              loadConversation={loadConversation}
              {...comms.workChat}
              // The line to the server is part of it: once it is back, a history that did not load is read again.
              revision={resetVersion + (server?.lost ?? "")}
              waitNote={waitNote}
            />
          </Window>
        </div>
      )}
      {exclusion.dialog}
      {server && owner && <UpdateWindow />}
      {!panel && bar}
      <div className={styles.alerts}>
        {server?.lost && <LostNotice text={server.lost} />}
        {feedback && !showGuide && (
          <button className={styles.feedback} onClick={() => inform("")}>
            <Notice error>{feedback}</Notice> ×
          </button>
        )}
      </div>
      {status.text && !feedback && !showGuide && (
        <div className={styles.status}>
          <Notice>{status.text}</Notice>
        </div>
      )}
      {showGuide && !hullGateOpen && (
        <Intro
          profile={initialProfile}
          initialStep={started ? 1 : step}
          onProfile={saveProfile}
          onClose={started ? close : undefined}
          connection={(previous) => (
            <>
              {feedback && <Notice error>{feedback}</Notice>}
              {pending?.embedded ? (
                provider
              ) : (
                <FirstConnection
                  data={directory}
                  locked={working}
                  canLink={canLink}
                  onLive={canLink ? live : undefined}
                  cancel={previous}
                  skip={() => void finish(directory, false)}
                />
              )}
            </>
          )}
        />
      )}
      {card?.open && (
        <Window size="note" title={t.brief} onClose={() => setCard({ ...card, open: false })}>
          <PlanCard block={card.block} />
        </Window>
      )}
      {shownPanel && shownPanel !== "chat" && !showGuide && (
        <div inert={panel === "terminal"} hidden={panel === "chat"}>
          <Window
            key={windowOf(shownPanel)}
            title={shownPanel === "dashboard" ? label : t[shownPanel]}
            onClose={() => { if (panel !== "chat") close(); }}
            back={
              panels.length > 1
                ? () => {
                    if (panel === "chat") return;
                    setPending(undefined);
                    if (shownPanel === "phone") setPhoneDraft(undefined);
                    back();
                  }
                : undefined
            }
            size={
              shownPanel === "phone"
                ? "medium"
                : ["vault", "hulls", "ark", "awakening", "invite", "canon", "tasks", "crew", "dashboard", "add", "terminal"].includes(shownPanel)
                  ? "large"
                  : "note"
            }
          >
            {shownPanel === "provider" && provider}
            {shownPanel === "phone" && server?.session.user && phoneDraft && (
              <div className={styles.phoneWindow}>
                <Phones paused={paused} draft={phoneDraft} />
              </div>
            )}
            {shownPanel === "canon" && server && <CanonApproval />}
            {shownPanel === "invite" &&
              (server ? (
                <Membership
                  mode="invite"
                  session={server.session}
                  publicUrl={server.session.external ? location.origin : publicUrl}
                  ensureAddress={async () => setPublicUrl((await ensureAddress()).url)}
                  externalLink={publicLink}
                />
              ) : (
                <Notice>{t.inviteOnly}</Notice>
              ))}
            {(shownPanel === "settings" || shownPanel === "about") && (
              <Settings
                {...address.settings}
                externalLink={publicLink}
                hosted={canLink}
                participant={!owner}
                about={shownPanel === "about"}
                credits={life.scene?.version && life.scene.root + "assets/credits.txt"}
                value={settings}
                characterDecisions={directory.characterDecisions}
                onCharacterDecisions={canLink ? enabled => commitDirectory({...directory, characterDecisions:enabled}) : undefined}
                gameMode={directory.gameMode}
                onGameMode={canLink ? enabled => commitDirectory({...directory, gameMode:enabled}) : undefined}
                onSave={(next) =>
                  saveSettings(next, {
                    serverOwned: !!server && owner,
                    serverName: () => server?.goal()?.name ?? settings.name,
                    saveName: (name) => savePurpose(server, purpose, goalRecord(purpose, name)),
                    stored: config,
                    store: (value) => save("settings", value),
                    apply: configure,
                  })
                }
                accountEmail={server?.session.user && <AccountEmail session={server.session} />}
                messengers={server?.session.user && <MessengerLinks paused={paused} />}
                repository={server?.session.user && owner && <Repository />}
              />
            )}
            {shownPanel === "tasks" && (
              <Profiles.Provider value={contacts}>
                <Assignments
                  {...address.task}
                  directory={directory}
                  waiting={(id, owners) => capWait(rosterDirectory, id ?? keeperOf(rosterDirectory, owners)?.id ?? "", language)}
                  items={items}
                  goal={confirmedTitle(purpose, confirmed)}
                  subgoals={purpose.subgoals}
                  past={purpose.past}
                  onTalk={(id) => {
                    openAgentChat(id);
                    setPanels(["chat"]);
                  }}
                  onSendToPhone={server?.session.user ? openTaskPhone : undefined}
                  groups={groups.list}
                  onDiscuss={(chat) => {
                    openChat(chat);
                    setPanels(["chat"]);
                  }}
                  onGoal={owner ? discuss : undefined}
                  paused={paused}
                  owner={owner}
                  viewer={owner ? "captain" : server?.session.user?.id}
                  canAttach={canLink}
                  onSave={editItems}
                />
              </Profiles.Provider>
            )}
            {(shownPanel === "crew" || shownPanel === "add") && (
              <>
                <Crew
                  key={shownPanel}
                  {...address.crew}
                  directory={rosterDirectory}
                  machineResources={machineResources}
                  onlinePhones={onlinePhones}
                  devicesLoading={!!server?.session.user && remotes === undefined}
                  profiles={contacts}
                  memberTools={canLink ? renderMemberTools : undefined}
                  personTools={server?.session.user ? (member) => <TelegramNick key={member.id} member={member.id} paused={paused} /> : undefined}
                  memberLife={server && world === true ? renderMemberLife : undefined}
                  extraDepartments={departmentNames}
                  repositoryConnected={repositoryConnected}
                  startAdding={shownPanel === "add"}
                  paused={paused}
                  onChange={owner || invited ? updateTeam : undefined}
                  viewer={server?.session.user?.id}
                  onInvite={owner ? () => go("invite") : undefined}
                  phonePanel={server?.session.user ? <Phones paused={paused} /> : undefined}
                  loadModels={canLink ? loadModels : undefined}
                  periodLabel={periodLabel}
                  loadTokens={signsIn ? loadTokens : undefined}
                  loadRuntime={canLink ? loadRuntime : undefined}
                  machineDetail={(id) => server?.session.user && (
                    <Fragment key={id}>
                      <ComputerAccess machine={id === "local" ? "" : id} installation={async () => {
                        const { server: ship, installer } = await fleet();
                        return { server: ship, installer: import.meta.env.VITE_HORNHOOF_KIT_ORIGIN ?? installer ?? location.origin };
                      }} />
                      {id !== "local" && (
                        <Machines detailId={id} onChange={install} onResources={receiveResources} onRevoked={(computer) => rewriteCrew((crew) => withoutSignIns(crew, computer))} />
                      )}
                    </Fragment>
                  )}
                  machinePanel={
                    server?.session.user ? (
                      <Machines
                        ensureAddress={ensureAddress}
                        installerOrigin={import.meta.env.VITE_HORNHOOF_KIT_ORIGIN}
                        onChange={install}
                        onResources={receiveResources}
                      />
                    ) : undefined
                  }
                  canLink={signsIn}
                  onLive={signsIn ? live : undefined}
                  onSignIn={signsIn ? signInAgain : undefined}
                  onDeleteSignIn={signsIn ? leaveProfile : undefined}
                  onTerminal={owner ? (id) => openAgentTerminal(id, "profile") : undefined}
                  onChat={openAgentChat}
                  onExclude={owner && server ? exclusion.request : undefined}
                />
              </>
            )}
            {shownPanel === "vault" && (
              <Vault />
            )}
            {shownPanel === "hulls" && (
              <Hulls
                paused={paused}
                owner={owner}
                hosted={hosted}
              />
            )}
            {shownPanel === "ark" && (
              <Ark
                paused={paused}
                owner={owner}
              />
            )}
            {shownPanel === "awakening" && (
              <Awakening
                paused={paused}
                owner={owner}
              />
            )}
            {shownPanel === "dashboard" && (
              <div className={styles.dashboardStack}>
                <Overview
                  goal={project}
                  board={activeBoard}
                  onTasks={() => go("tasks")}
                  onDiscuss={owner ? discuss : undefined}
                />
                {server && (
                  <ProjectTools
                    snapshot={sandboxSnapshot}
                    owner={canLink}
                    paused={paused}
                  />
                )}
              </div>
            )}
          </Window>
        </div>
      )}
      {panel === "terminal" && (
        <TerminalPage title={t.terminal}>
          <Terminal
            channel={liveTerminal}
            onState={setup.onState}
            onFile={(file) => layOnTerminal(terminalId, file)}
            memberId={terminalId}
            directory={directory}
            paused={paused}
            returnTo={terminalFrom === "profile" ? "profile" : "chat"}
            onBack={() => terminalFrom === "chat" ? talk({ view: "talk", id: terminalId }) : back()}
            onConnect={() => setPanels(["crew"])}
            clients={clientVersions}
            onSignIn={signInFor(directory, terminalId, canLink, signInAgain, server?.session.user?.id)}
          />
        </TerminalPage>
      )}
    </ScreenStrip.Provider>
  );
}
