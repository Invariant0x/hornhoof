import Phones, { useOnlinePhones } from "../../slices/shared/phones/ui/web/view";
import { flushSync } from "react-dom";
import { useState, useEffect, useMemo, useRef, useCallback } from "react";
import { useCopy, useLocale } from "#locale";
import { Button, Notice, Window } from "#controls";
import { listModels, periodLabel, readTokens, retryHandIn, runtimeFacts, useClientUpdates, useUsage, useSignIns, sameKind, twinOf, withNoTelemetry, ProviderLink, request } from "../../slices/shared/providers/ui/web";
import { backend } from "./route";
import { firstPanels, knownOf, talkOf, useAddressHost, useAddressStart } from "./hostAddress";
import CanonApproval from "../../slices/shared/canon-approval/ui/web";
import Settings, { config, normalise, startingSettings, UpdateWindow } from "../../slices/shared/settings/ui/web";
import { useExecution } from "./execution";
import { useQuietStatus } from "../../platform/web/ui/status";
import { words } from "./words";
import Crew, { configureHire, queueNewMembers, agentPrompt, skillIds, skillLibraryOptions, PROVIDER_NAMES, providerId, activeAccount, confirmSubscription, staffPlan, galleryCast, localizeTeam, leaders, FirstConnection, savedTeam, saveTeam, inLanguage, profileChanged, startingCrew, chatGate, renameCaptain, captainOf, connectedAgent, localMachine, namesById, officer, OFFICER_ID, reachable, keepHidden, firstAgentId, officerOf, dismissedIds, goneIds, rosterOf, namedCrew, buildHostContacts, useExclusion, capWait } from "../../slices/shared/crew/ui/web";
import { createDepartment, fetchDepartments, type Department, createPlanDepartments } from "../../slices/shared/departments/ui/web";
import ProjectTools, {
  ProjectToolProposalDialog,
  useProjectToolChat,
  type SandboxSnapshot,
} from "../../slices/shared/project-tools/ui/web";
import { listProjectSkillBlocks, type ProjectSkillBlock } from "../../slices/shared/skills/ui/web";
import { portraitUrl } from "../../platform/web/portrait";
import { type Project } from "./project";
import { currentPurpose } from "./expedition";
import { earnedMaterials, localLedger, mayLaunch, phoneText, saveTasks, taskWords } from "../../slices/shared/assignments/ui/web";
import Membership, { AccountEmail, updateProfile, removePerson } from "../../slices/shared/membership/ui/web";
import Machines, { allOffline, keepMachines, listingInterval, listMachines, revokeMachine } from "../../slices/shared/machines/ui/web";
import PublicLink, { ensureAddress } from "../../slices/shared/public-link/ui/web/view";
import Repository, { readRepository } from "../../slices/shared/repository/ui/web/view";
import { Review, useMission, goalContinuationRule, isDialogue, mayOpenOfficer, officerReadiness, officerSeat, officerWords, withOfficer, officerInstructions, conversationOf, withoutOpeningLabel, type QueueState, attemptAnswered, attemptTurnKey, forgetAttempt, heldChances, openingRequestId, redeliver, releasedOpening, heldDelivery, heldKey, holdMore, nextLetter, opensOfficerChat, releaseHeld, resumesOfficerThread, withFiles } from "../../slices/shared/first-officer/ui/web";
import { useCompanyClock } from "../../slices/shared/control/ui/web";
import { proposeScheduleIntent } from "../../slices/shared/schedules/ui/web";
import { awaitDecision, directScope, historyFromLog, joinPrompts, readDirectHistory, closePlan, createTurnKeyGenerator, stableRequestId, deliverLetter, savedError, wasSavedError } from "../../slices/shared/inbox/ui/web";
import TeamLog, { WorkChat, keepParticipants, consentWords, type MeetingSession, meetingSession, refusalText, meetingToolPrompt, chatAnswer } from "../../slices/shared/team-log/ui/web";
import type {
  Brief,
  Connection,
  Member,
  Subgoal,
  WorkItem,
  Directory,
  Machine,
  MachineResources,
  ModelOption,
  Receipt,
} from "@contract";
import {
  readFlightSeconds,
  portraits as sheet,
  type Sailor,
  readPosts,
  sampleHash,
  withPost,
  LIFE_ID,
  LIFE_ENDPOINT,
  hasPerson,
  useLife,
  readPendingHullDraft,
} from "./world";
import { Bridge, Sound, Life, Hulls, Ark, Awakening, HullIntegrityBanner, HullPinGate } from "./lazyWorld";
import styles from "./preview.module.css";

import { boardProposalKey, boardShown, confirmedTitle, hasStarted, isConfirmed, startTitle, overviewShown, boardWords, goalOf, goalRecord as buildGoalRecord, lastTitle, remember, savePurpose, type Purpose } from "../../slices/shared/goals/ui/web";
import Goals, { Overview, boardReply, hasActivity, type Goal, useBoardProposal } from "../../slices/shared/goals/ui/web";
import { sendLive } from "./liveTerminal";
import Terminal, { useLiveTerminal } from "../../slices/shared/terminals/ui/web";
import { useWorkshop } from "./Workshop";
import { afterWizard, guideStep, Intro, opensGuide, shipNameOf, type Profile } from "../../slices/shared/welcome/ui/web";
import Vault from "../../slices/shared/vault/ui/web/view";
import { fetchAgentSkillInstructions } from "../../slices/shared/skills/ui/web";
import Assignments from "../../slices/shared/assignments/ui/web";
import { saveBoard } from "./boardApproval";
import { read, save } from "#storage";
import { type Panel, windowOf } from "./panel";
import { useWorldPresent, WorldlessNav } from "./shell";
import { saveSettings, shownName } from "./settingsSave";
import { showTitle } from "./title";
import { createChatActions, scheduleToolPrompt } from "./actions";
import { profileOptions } from "../../slices/shared/crew/ui/web";
import type { ConsentPlan, PendingConsent } from "../../slices/shared/team-log/ui/web";
import { ActionConsent } from "./ActionConsent";
import { useCentreGroups } from "./centreGroups";
import { useCommsHost, useHostInbox } from "./delivery";
import { bridgeVoice, voiceTo } from "./bridgeVoice";
import { loadChatOf } from "./officerChat";
import { MemberTools } from "./MemberTools";
import { teamDepartmentsOf, teamDirectoryOf } from "./teamMap";
import { acceptedPlan } from "./acceptPlan";
import { pinFiles } from "../../slices/shared/message-media/ui/web";
import { afterSignIn, renewedProfile, repeatSignIn, type Pending } from "./signInAgain";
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

export default function Preview({ server, logout }: { server?: Project; logout?: () => void }) {
  const { language } = useLocale();
  const t = {
    ...useCopy(words),
    ...useCopy(consentWords),
    ...useCopy(officerWords),
    ...useCopy(boardWords),
    ...useCopy(taskWords),
  };
  const owner = !server || server.owner;
  const hosted = !!server;
  const canLink = !!server?.localOwner;
  const artOnly = !server && sampleHash(location.hash);
  const [saved] = useState(() => server?.goal());
  const [settings, configure] = useState(() =>
    startingSettings(config(), !!server, { saved: saved?.name, pendingHull: readPendingHullDraft()?.shipName }),
  );
  useEffect(() => showTitle(document, settings.name), [settings.name]);
  const [started, markStarted] = useState(() => hasStarted(saved, !!server, artOnly, !!read("started")));
  const [confirmed, markConfirmed] = useState(() => isConfirmed(saved));
  const [pending, setPending] = useState<Pending>();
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
    setResources((old) => JSON.stringify(old) === JSON.stringify(next) ? old : next);
  }, []);
  const install = useCallback((nodes: Machine[]) => {
    setRemotes((old) => keepMachines(old, nodes));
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
  const rosterDirectory = useSignIns(useUsage(directory, canLink && panel === "crew", backend), canLink && panel === "crew", backend);
  // A local viewer's previous trip must never seed a new hosted ship.
  const inFlight = artOnly || (started && confirmed && !!purpose.title.trim());
  const [initialElapsed] = useState(() => hosted ? 0 : readFlightSeconds());
  const clock = useCompanyClock({ hosted, owner, initialElapsed, started: inFlight });
  const paused = clock.paused;
  const skillLibraryRef = useRef<readonly { label: string }[]>([]);
  const execution = useExecution({
    server,
    directory,
    purpose,
    confirmed,
    paused,
    skillLibrary: () => skillLibraryRef.current,
  });
  const [dismissed, discharge] = useState<readonly string[]>(() => {
    return dismissedIds(read("dismissed"));
  });
  // Who is no longer aboard: excluded on the server (F76, every device) or gone through the 3D airlock.
  const gone = useMemo(() => goneIds(directory, dismissed), [directory, dismissed]);
  const { parseChatAction, parseMeetingTurnReply, consentPorts } = useMemo(() => createChatActions(dismissed), [dismissed]);
  const { inbox, deliverDirect, deliverOfficerMission, deliverMeeting } = useHostInbox({
    parseMeetingTurnReply,
    enabled: canLink,
    paused,
    directory,
    execution,
    onOwnerAction: (id) => setup.request(id),
  });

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
    lineLive: (id) => inbox?.lineLive(id), open: openAgentTerminal, setPanels: (update) => setPanels((stack) => update(stack) as Panel[]),
  });
  const [workId, selectWorkId] = useState(start?.workId);
  const groups = useCentreGroups(!!server?.session.user, start?.groupId);
  const [workOpened, mountChat] = useState(false);
  // F76: a chat once shown stays mounted under the terminal and other screens, so its typed text survives.
  if (panel === "chat" && !workOpened) mountChat(true);
  function workConversation(id?: string) {
    closeMeeting();
    selectWorkId(id);
    setPanels(["chat"]);
  }
  const [meeting, setMeeting] = useState<MeetingSession>();
  const [meetingIds, setMeetingIds] = useState<readonly string[]>([]);
  // Success is a quiet status kept apart from errors; it clears itself and on navigation.
  const [status, announce] = useQuietStatus(`${panel ?? ""}|${meeting ? "meeting" : ""}`);
  const [pendingConsent, setPendingConsent] = useState<PendingConsent>();
  const [consentBusy, setConsentBusy] = useState(false);
  const [consentError, setConsentError] = useState("");
  const [officerBusy, setOfficerBusy] = useState(false);
  // Request ids this page handed to the inbox, and the captain's letters the queue reports as waiting for a sender.
  const sentRef = useRef(new Set<string>());
  const [due, setDue] = useState<QueueState["due"]>([]);
  const triedDueRef = useRef<QueueState["due"]>(undefined);
  const nextTurnKey = useRef(createTurnKeyGenerator()).current;
  const officerBusyRef = useRef(false);
  // Remembered across reloads in the host's storage (like «started»): the officer's first chat is opened once, not at every entry.
  const prompted = useRef(read("officerPrompted") === true);

  const handleMeetingParticipants = useCallback((ids: readonly string[]) => {
    setMeetingIds((prev) => keepParticipants(prev, ids));
  }, []);

  const closeMeeting = useCallback(() => {
    setMeeting(undefined);
    setMeetingIds((prev) => (prev.length ? [] : prev));
  }, []);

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
  const [projectSkills, setProjectSkills] = useState<ProjectSkillBlock[]>([]);
  const [projectSkillsError, setProjectSkillsError] = useState(false);
  const [departments, setDepartments] = useState<readonly Department[]>([]);
  const [departmentsVersion, setDepartmentsVersion] = useState(0);
  const departmentNames = useMemo(() => departments.map((d) => d.name), [departments]);
  const teamDirectory = useMemo(() => teamDirectoryOf(directory), [directory]);
  const teamDepartments = useMemo(() => teamDepartmentsOf(departments), [departments]);
  const skillLibrary = useMemo(
    () => [...projectSkills, ...skillLibraryOptions(language)],
    [language, projectSkills],
  );
  skillLibraryRef.current = skillLibrary;
  const [repositoryConnected, setRepositoryConnected] = useState(false);
  const mission = useMission(directory, skillLibrary, useMemo(() => profileOptions(language), [language]), repositoryConnected);
  const hasMissionThread = Boolean(mission.thread);
  useEffect(() => {
    if (!server || !owner) {
      setProjectSkills([]);
      setProjectSkillsError(false);
      setDepartments([]);
      return;
    }
    const ctrl = new AbortController();
    // No repository named yet is an answer of `{}`: the sign stays off.
    void readRepository(ctrl.signal)
      .then((record) => {
        if (!ctrl.signal.aborted) setRepositoryConnected(!!record.url);
      })
      .catch(() => {});
    void listProjectSkillBlocks(ctrl.signal)
      .then((items) => {
        if (!ctrl.signal.aborted) {
          setProjectSkills(items);
          setProjectSkillsError(false);
        }
      })
      .catch(() => {
        // Keep the last loaded list visible and surface a non-destructive notice instead of silently emptying.
        if (!ctrl.signal.aborted) setProjectSkillsError(true);
      });
    return () => ctrl.abort();
  }, [server, owner, hasMissionThread, shownPanel]);
  useEffect(() => {
    if (!server || !owner || server.session.external) return;
    const ctrl = new AbortController();
    void fetchDepartments(ctrl.signal)
      .then((state) => {
        if (!ctrl.signal.aborted) setDepartments(state.departments);
      })
      .catch(() => {
        // Keep the last loaded department names on transient failure.
      });
    return () => ctrl.abort();
  }, [server, shownPanel, departmentsVersion]);
  const missionSerialRef = useRef(mission.serial);
  missionSerialRef.current = mission.serial;
  const missionActiveRef = useRef(hasMissionThread);
  missionActiveRef.current = hasMissionThread;
  const mira = officerOf(directory);
  const officerId = mira?.id ?? OFFICER_ID;
  const subscription = activeAccount(directory, mira);
  const connected = !!subscription;
  useEffect(() => {
  }, [mission.serial, hasMissionThread]);

  useEffect(() => {
    if (!canLink) {
      setPhoneDraft(undefined);
      setPanels((prev) => (prev.includes("phone") ? prev.filter((p) => p !== "phone") : prev));
    }
  }, [canLink]);

  useEffect(() => {
    if (!canLink || !confirmed) {
      setPendingConsent(undefined);
      setConsentError("");
    }
  }, [canLink, confirmed]);

  useEffect(() => {
    if (!meeting || panel) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        closeMeeting();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [meeting, panel, closeMeeting]);

  const activeBoard = boardShown(purpose, confirmed);
  const label = activeBoard.label || t.dashboard;
  const liveTerminal = useLiveTerminal(directory, terminalId, panel === "terminal" && canLink, sendLive);
  const clientsShown = panel === "terminal" && !!ownAccount(directory, terminalId, canLink);
  const clientUpdates = useClientUpdates(backend("local"), terminalId, clientsShown);
  const items = purpose.tasks;
  const life = useLife(!!server && world === true && (!panel || panel === "crew"));
  const crewNames = useMemo(
    () => namesById(directory),
    [directory],
  );
  const { bar, receive, ...yard } = useWorkshop(
    paused || panel === "start",
    !settings.motion,
    earnedMaterials(ledger),
    t.taskHint,
    server,
    crewNames,
  );
  const addressAct = { setPanels, openProfile, openTerminal, setTerminalFrom, closeMeeting, selectWorkId, dispatch };
  const address = useAddressHost(start, { stack, profileId, terminalId, terminalFrom, workId }, knownOf(directory, items, gone), addressAct, groups);
  const deviceListOpen = listingMachines && address.crew.tab === "machines";
  const onlinePhones = useOnlinePhones(!!server?.session.user && listingMachines && !paused);
  useEffect(() => {
    if (!server?.session.user || deviceListOpen) return;
    const controller = new AbortController();
    const refresh = async () => {
      try {
        const nodes = await listMachines(controller.signal, receiveResources);
        if (!controller.signal.aborted) install(nodes);
      } catch {
        if (!controller.signal.aborted) setRemotes(allOffline);
      }
    };
    void refresh();
    const timer = window.setInterval(
      () => {
        if (!document.hidden) void refresh();
      },
      listingInterval(listingMachines),
    );
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [canLink, install, listingMachines, receiveResources, deviceListOpen, server]);

  // F54/P3: the officer's seat — aboard, empty (a skipped welcome) or gone (never brought back).
  const seat = officerSeat(directory, gone);
  const resumedRef = useRef(false);
  useEffect(() => {
    // F54/P3: the first run opens the officer's chat at once; the model speaks first when it is ready.
    if (opensOfficerChat({ confirmed, started, prompted: prompted.current, hasThread: !!mission.thread, panelOpen: !!panel, officer: seat === "present" })) {
      prompted.current = true;
      save("officerPrompted", true);
      mission.start();
      dispatch({ view: "talk", id: officerId });
    } else if (resumesOfficerThread({ confirmed, started, owner, prompted: prompted.current, hasThread: !!mission.thread, panelOpen: !!panel, officer: seat === "present" })) {
      resumedRef.current = true;
      mission.start();
    } else if (confirmed && resumedRef.current) {
      // Approved elsewhere: the thread resumed here, with nothing drafted in it, would only hide the chat.
      resumedRef.current = false;
      const thread = mission.thread;
      if (thread?.kind === "main" && !thread.plan && !thread.draft) mission.stop();
    }
  }, [started, confirmed, panel, seat, owner, !!mission.thread]);
  const [posts, setPosts] = useState(() => readPosts(read("assignments")));
  const assign = (id: string, room?: number) => {
    const next = withPost(posts, id, room);
    save("assignments", next);
    setPosts(next);
  };
  const rosterIds = useMemo(() => rosterOf(directory, gone), [directory, gone]);
  const leaderIds = useMemo(() => leaders(directory.members), [directory.members]);
  const { contacts, bridgeContacts, workingIds } = buildHostContacts({
    directory,
    roster,
    items,
    dismissed: gone,
    labels: { off: t.off, away: t.away, board: t.board },
    artOnly,
    fallbackPortrait: artOnly ? { sheet: portraits, pictures } : undefined,
  });
  const exclusion = useExclusion({
    directory,
    owner,
    server,
    newRequestId: (id) => stableRequestId("exclude", id, nextTurnKey(), id),
    excluded: (id) => {
      if (panel === "terminal" && terminalId === id) back();
    },
    person: canLink
      ? { working: workingIds, signOut: (account) => deleteSignIn(account), disconnect: revokeMachine, save: rewriteCrew, remove: removePerson }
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
  const [toolsRefreshKey, setToolsRefreshKey] = useState(0);
  const projectToolChat = useProjectToolChat({
    snapshot: sandboxSnapshot,
    owner: canLink,
    paused,
    enabled: Boolean(server && canLink && confirmed),
    onChanged: () => setToolsRefreshKey((k) => k + 1),
  });
  /** The history keeps the officer's replies as they came: the blocks for the app are taken out where they are shown. */
  const readReply = (raw: string) => projectToolChat.sanitizeAssistantMessage(boardReply(raw, t.invalidBoard).text);
  const showOverview = overviewShown(activeBoard, hasActivity(project));
  const board = useBoardProposal(
    project,
    activeBoard,
    boardProposalKey(confirmed, mira ? subscription : undefined, mira ? skillIds(mira) : undefined),
  );
  const [previewBoard, setPreviewBoard] = useState(false);
  async function approveBoard() {
    if (!board.draft || !server || !canLink || paused || !confirmed) return;
    const draft = board.draft;
    const save = () => server.putGoal(goalRecord({ ...purpose, board: draft }));
    if (!(await saveBoard({ board: draft, save, update }))) {
      inform(t.failed);
      return;
    }
    board.discard();
    setPreviewBoard(false);
  }
  const shown = useRef(language);
  useEffect(() => {
    const picked = shown.current !== language;
    shown.current = language;
    const told = owner ? inLanguage(server?.crew(), language, picked) : undefined;
    if (!told) return;
    const data = keepHidden(server?.crew(), told);
    team((crew) => ({ ...crew, locale: language }));
    void saveTeam(server, data);
  }, [server, owner, language]);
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
          configure((old) => ({ ...old, name: next?.name ?? old.name }));
        }
        if (changed.shipyard || changed.decor) reload.current.receive();
      }),
    [server],
  );

  const publicLink = server?.session.user ? <PublicLink onUrl={setPublicUrl} /> : undefined;
  const goalRecord = (next: Purpose, name = settings.name, done = started, approved = confirmed) =>
    buildGoalRecord(next, name, done, approved);
  function saveGoal(next: Purpose, name = settings.name): Promise<boolean> {
    return savePurpose(server, next, goalRecord(next, name));
  }
  function editItems(tasks: WorkItem[]) {
    return saveTasks({ server, purpose, tasks, update, remember, collect });
  }
  function updateTeam(input: Directory) {
    if (paused) return;
    const next = canLink ? queueNewMembers(directory, input) : input;
    const data = keepHidden(server?.crew(), withNoTelemetry(next));
    if (next !== input) return commitDirectory(data);
    team(data);
    return saveTeam(server, data);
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
  function openMeeting(ids?: readonly string[], options?: Omit<MeetingSession, "initialIds">) {
    if (!canLink) return;
    setPanels(["chat"]);
    mountChat(true);
    yard.toggle(false);
    setMeeting(
      meetingSession(directory, ids, options, activeAccount, (guests) =>
        stableRequestId("gather", guests, nextTurnKey(), ""),
      ),
    );
  }
  function openTaskPhone(task: WorkItem) {
    if (!canLink) return;
    const text = phoneText(task);
    if (!text) return;
    setPhoneDraft(text);
    go("phone");
  }
  function beginConversation(parent?: string, selected?: Subgoal) {
    if (!owner) return;
    if (!connected) {
      go("add");
      return;
    }
    closeMeeting();
    close();
    prompted.current = true;
    save("officerPrompted", true);
    mission.start(parent, selected);
    dispatch({ view: "talk", id: officerId });
  }
  function discuss() {
    if (!connected) {
      go("add");
      return;
    }
    if (!confirmed && !mission.thread) mission.start();
    talk({ view: "talk", id: officerId });
  }
  function live(_provider: string, _data: Directory, account: Connection, target?: string) {
    if (!canLink) return;
    if (paused) return inform(t.paused);
    if (!providerId(account.provider)) {
      inform(t.unavailable);
      return;
    }
    setPending({ account, target, embedded: panel === "start" });
    if (panel !== "start") go("provider");
  }
  const deleteSignIn = (account: Connection) =>
    request(backend(account.machineId) + "/profiles", { action: "delete", id: account.profileId });
  function signInAgain(account: Connection) {
    const again = repeatSignIn(account, canLink);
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
  async function finish(data: Directory, ask: boolean) {
    if (working) return;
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
          mission.start();
        }
        dispatch({ view: "talk", id: officerId });
      }
    } catch {
      inform(t.failed);
    } finally {
      setWorking(false);
    }
  }
  function linked(profileId: string) {
    if (!pending) return;
    const close = () => {
      setPending(undefined);
      back();
    };
    afterSignIn(pending, close, () => {
      // F100: the same account as a record that is there joins it instead of standing beside it.
      if (!sameKind(hiringTeam.current, pending.account).length) return connect(pending, profileId);
      void twinOf(hiringTeam.current, pending.account, profileId, backend).then((twin) => {
        if (!twin) return connect(pending, profileId);
        // Signed in there already: that record takes the fresh sign-in and nothing else. The old one stays on the
        // computer: removing it would take its conversations' history with it.
        if (twin.machineId === pending.account.machineId) return connect({ ...pending, account: twin }, profileId);
        const { name, cap, enabled } = twin;
        const account = { ...pending.account, name, cap, enabled, group: twin.group ?? twin.id };
        connect({ ...pending, account }, profileId);
      });
    });
  }
  function connect(pending: Pending, profileId: string) {
    const linked = confirmSubscription(hiringTeam.current, pending.account, profileId, language, pending.target, gone);
    if (pending.embedded || linked.bind) void finish(linked.directory, linked.bind);
    else {
      updateTeam(linked.directory);
      setPending(undefined);
      setPanels(["crew"]);
    }
  }
  const provider = pending && (
    <ProviderLink
      embedded={pending.embedded}
      endpoint={backend(pending.account.machineId)}
      computer={pending.account.machineId === "local" ? undefined : directory.machines.find((m) => m.id === pending.account.machineId)?.name}
      provider={PROVIDER_NAMES[providerId(pending.account.provider)!]}
      name={pending.account.name}
      profileId={renewedProfile(pending)}
      onConnected={linked}
      onLocalModel={() => setPending({ ...pending, account: { ...pending.account, provider: "Local model" } })}
      onCancel={() => {
        setPending(undefined);
        if (!pending.embedded) back();
      }}
    />
  );
  const [launch, setLaunch] = useState<{ taskId: string; agentId: string }>();
  useEffect(() => {
    if (!launch) return;
    setLaunch(undefined);
    const task = mayLaunch(purpose.tasks, launch, { canLink, paused });
    if (!task) return;
    void execution
      .run(task.id, launch.agentId)
      .catch((e) => inform(e instanceof Error ? e.message : t.failed));
  }, [launch]);
  async function accept(brief: Brief, run?: { taskId: string; agentId: string }) {
    if (!owner || !mission.thread || !connected || paused) throw Error(t.unavailable);
    const plan = await acceptedPlan(brief, mission.thread.kind === "main", {
      staffed: () => staffPlan(hiringTeam.current, brief, projectSkills),
      purpose: () => (server ? currentPurpose(server, purpose.title) : purpose),
      changed: t.hiring,
      hire: canLink ? async (team, person, role) => {
        const profileId = activeAccount(team, person)?.profileId;
        if (!profileId) throw Error(t.unavailable);
        const id = stableRequestId("planhire", officerId, role.id, JSON.stringify([brief.title, role, profileId]));
        const configured = await configureHire(team,{id,person,profileId},brief.tasks,hiringPorts,new AbortController().signal);
        if (!configured) throw Error(t.hiring);
        return configured;
      } : undefined,
    });
    // Read after the plan: the stored crew, too, is the one of now.
    const data = keepHidden(server?.crew(), plan.crew);
    const next = plan.purpose;
    // The captain's files of this talk are on the tasks before the first letter of a task is written.
    if (server) await pinFiles(`direct:${officerId}`, brief.tasks.map((task) => task.id));
    if (server)
      await server.start({
        crew: data,
        work: server.assignments(next),
        goal: goalRecord(next, server.goal()?.name ?? settings.name, true, true),
      });
    else {
      save("directory", data);
      remember(next);
    }
    update(next);
    team(data);
    markConfirmed(true);
    inform("");
    announce(t.saved);
    mission.stop();
    close();
    if (run) setLaunch(run);
    // F54→F55: after the launch, which never waits for them.
    if (brief.departments?.length) void setUpDepartments(brief.departments);
  }

  // Another tab or device approved the goal: its talk of the goal is over here too, and nothing is complained of.
  useEffect(() => {
    if (confirmed && mission.thread?.kind === "main") mission.stop();
  }, [confirmed]);

  // The departments of the approved plan. A failure is told and changes nothing about the plan or its launch.
  async function setUpDepartments(planned: NonNullable<Brief["departments"]>) {
    try {
      // Each attempt reads the current revision before it writes.
      await createPlanDepartments(planned, { fetch: fetchDepartments, create: createDepartment });
    } catch (error) {
      inform(`${t.departmentFailed} ${error instanceof Error ? error.message : t.failed}`);
    }
    // The list the host loads is read again, so the map shows what now exists.
    setDepartmentsVersion((n) => n + 1);
  }

  async function confirmConsent(plan: ConsentPlan) {
    if (!pendingConsent || consentBusy || paused || !canLink || !confirmed) return;
    if (plan.kind === "unavailable") {
      setConsentError(refusalText(plan, t, t.unavailable));
      return;
    }
    setConsentBusy(true);
    // Only the one applied goes: another may have come meanwhile and still waits.
    const done = () => setPendingConsent((now) => (now === pendingConsent ? undefined : now));
    setConsentError("");
    try {
      switch (plan.kind) {
        case "schedule": {
          const consent = pendingConsent as Extract<PendingConsent, { kind: "schedule" }>;
          await proposeScheduleIntent({
            requestId: consent.id,
            actorId: consent.actorId,
            targetAgentId: consent.targetId ?? consent.actorId,
            userInstruction: consent.userInstruction,
            order: consent.order,
            minutes: consent.minutes,
            at: consent.at,
            timeZone: consent.timeZone,
          });
          done();
          inform("");
          announce(t.consentApplySchedule);
          break;
        }
        case "meeting":
          done();
          openMeeting(plan.ids, plan.options);
          break;
        case "direct": {
          const consent = pendingConsent as Extract<PendingConsent, { kind: "direct" }>;
          await deliverDirect({
            id: `direct_${consent.id}`,
            recipientId: plan.recipientId,
            entry: consent.text,
            history: [],
            senderId: consent.actorId,
            scope: directScope(consent.actorId),
            source: "colleague",
          });
          done();
          inform("");
          announce(t.consentSent);
          break;
        }
      }
    } catch (error) {
      setConsentError(error instanceof Error ? error.message : t.failed);
    } finally {
      setConsentBusy(false);
    }
  }

  const missionReply =
    mission.thread && mira && seat === "present"
      ? async (input: string, told?: (receipt: Receipt) => void) => {
          if (paused) throw Error(t.paused);
          if (officerBusyRef.current && !confirmed) chances.renew();
          // A held answer goes only before the goal is approved, so after that it is refused, not held.
          if (confirmed && (!canLink || !subscription)) throw Error(t.unavailable);
          if (!canLink || !subscription || (officerBusyRef.current && !confirmed)) return hold(input);
          const attempt = { kind: "mission" as const, recipient: mira.id, scope: heldAtRef.current };
          const turnKey = attemptTurnKey({ read, save }, { ...attempt, text: input }, nextTurnKey);
          return askOfficer(
            input,
            (visible) => stableRequestId("mission", mira.id, turnKey, visible),
            told,
            () => attemptAnswered({ read, save }, attempt),
          );
        }
      : undefined;
  function applyQueue(state: QueueState) {
    if (state.due.length) setDue(state.due);
  }
  function markSent(id: string) {
    sentRef.current.add(id);
    return id;
  }
  // The last saved lines of the captain's conversation with the officer, for a turn asked when no thread is open.
  async function savedLines(userId: string) {
    if (!inbox || !mira) return [];
    const scope = directScope(userId);
    const page = await inbox.page(mira.id, { limit: 1, scope });
    const lines = withoutOpeningLabel(conversationOf(page.conversation, userId, scope));
    return lines.slice(-12).map(({ role, text }) => ({ role, text }));
  }
  // The captain's waiting letters are handed over with the current instructions; a queue reading is tried once.
  async function handOverDue(userId: string) {
    if (!mira) return;
    officerBusyRef.current = true;
    setOfficerBusy(true);
    const before = sentRef.current.size;
    try {
      const skillBlocks = await fetchAgentSkillInstructions(mira.id, "en");
      const instructions = officerInstructions(agentPrompt(mira, "en"), skillBlocks);
      const scopes = [directScope(userId), heldAtRef.current];
      const history = mission.thread?.history ?? (await savedLines(userId));
      const said = history.map((line) => ({ who: line.role === "user" ? ("me" as const) : ("mira" as const), body: line.text }));
      const answered = (letter: { requestId: string; text: string }) => forgetAttempt({ read, save }, mira.id, letter, scopes);
      await Promise.allSettled(
        redeliver(due, sentRef.current, {
          mission: (letters) =>
            mission.handOver(
              letters,
              async (letter, prompt, history, visible) => {
                const reply = await deliverOfficerMission({
                  id: markSent(letter.requestId),
                  dialogue: letters.find((l) => l.requestId === letter.requestId)?.scope !== "mission",
                  recipientId: mira.id,
                  prompt,
                  visible,
                  history,
                  senderId: userId,
                });
                answered(letter);
                return reply;
              },
              instructions,
              history,
            ),
          chat: (letter) => sendChat(mira.id, letter.text, said, letter.requestId).then(() => answered(letter)),
          direct: (letter) =>
            deliverDirect({
              id: markSent(letter.requestId),
              recipientId: mira.id,
              entry: letter.text,
              history: [],
              senderId: userId,
              scope: letter.scope,
              source: "captain",
            }).then(() => answered(letter)),
        }),
      );
    } finally {
      officerBusyRef.current = false;
      setOfficerBusy(false);
    }
    if (sentRef.current.size === before) return;
    refreshChat();
  }
  // One officer turn through the mission thread; `idOf` names the letter (the same id is no second letter).
  async function askOfficer(
    input: string,
    idOf: (visible: string) => string,
    told?: (receipt: Receipt) => void,
    onSaved?: () => void,
  ): Promise<string> {
    if (!mira) return "";
    const dialogue = isDialogue(confirmed, mission.thread);
    const scope = dialogue ? directScope(server?.session.user?.id) : "mission";
    officerBusyRef.current = true;
    setOfficerBusy(true);
    let saved = false;
    let receipt: Receipt | undefined;
    try {
      const skillBlocks = await fetchAgentSkillInstructions(mira.id, "en");
      const instructions = officerInstructions(agentPrompt(mira, "en"), skillBlocks);
      return await withFiles(mission.reply)(
        input,
        (prompt, history, visible) => {
          const reqId = markSent(idOf(visible));
          return deliverLetter({
            recipientId: mira.id,
            requestId: reqId,
            scope,
            inbox,
            onSaved,
            told: (r) => { receipt = r; },
            run: () =>
              deliverOfficerMission({
                id: reqId,
                dialogue,
                recipientId: mira.id,
                prompt,
                visible,
                history,
                senderId: server?.session.user?.id,
              }),
          }).then(
            (raw) => {
              saved = true;
              onSaved?.();
              return raw;
            },
            (error) => {
              if (wasSavedError(error)) saved = true;
              throw error;
            },
          );
        },
        instructions,
      ).then((answer) => {
        if (receipt) told?.(receipt);
        return answer;
      });
    } catch (error) {
      if (saved) {
        if (receipt) told?.(receipt);
        throw savedError(error);
      }
      throw error;
    } finally {
      officerBusyRef.current = false;
      setOfficerBusy(false);
    }
  }
  // An answer the captain wrote while no model was ready: kept per captain and thread, shown as theirs,
  // sent once per chance (the model became available), never in a loop. `chatVersion` re-reads the chat.
  const resetVersion = directory.members.filter(m=>m.memoryResetAt).map(m=>m.id+"-"+m.memoryResetAt).join(".");
  const heldAt = heldKey(server?.session.user?.id, mission.thread) + (mira?.memoryResetAt ? "-" + mira.memoryResetAt : "");
  const heldAtRef = useRef(heldAt);
  heldAtRef.current = heldAt;
  const [held, setHeld] = useState<string>();
  const [chatVersion, setChatVersion] = useState(0);
  const refreshChat = () => setChatVersion((n) => n + 1);
  useEffect(() => {
    const stored = read(heldAt);
    setHeld(typeof stored === "string" && stored ? stored : undefined);
    if (stored) refreshChat();
  }, [heldAt]);
  function hold(input: string): never {
    const text = input.trim();
    if (text) {
      setHeld(holdMore({ read, save }, heldAt, text));
      refreshChat();
    }
    throw savedError(new Error(""));
  }
  const askRef = useRef(askOfficer);
  askRef.current = askOfficer;
  const sendingAt = useRef(heldAt);
  const [chances] = useState(heldChances);
  const [sendHeld] = useState(() =>
    heldDelivery(
      (text) => {
        // The key waits with the held answer, so a lost response or a reload keeps one letter; once it went, it goes.
        const attempt = { kind: "mission" as const, recipient: officerId, scope: "held:" + sendingAt.current };
        const turnKey = attemptTurnKey({ read, save }, { ...attempt, text }, nextTurnKey);
        const id = stableRequestId("mission", officerId, turnKey, text);
        return askRef
          .current(text, () => id, undefined, () => attemptAnswered({ read, save }, attempt))
          .catch((error) => {
            // Already in the inbox: it went, so it is not held for another send.
            if (!wasSavedError(error)) throw error;
          });
      },
      (text) => {
        const rest = releaseHeld({ read, save }, sendingAt.current, text);
        // What did not fit that letter goes right after it.
        if (rest) chances.renew();
        if (heldAtRef.current === sendingAt.current) setHeld(rest);
      },
    ),
  );
  const modelAvailable = canLink && connected && !paused && !confirmed;
  useEffect(() => chances.observe(modelAvailable), [modelAvailable]);
  useEffect(() => {
    // Another window may have sent it meanwhile: only what is still stored goes.
    const stored = read(heldAt);
    if (held && stored !== held) return setHeld(typeof stored === "string" && stored ? stored : undefined);
    if (!held || !chances.take({ held: true, canLink, connected, paused, confirmed, busy: officerBusyRef.current })) return;
    sendingAt.current = heldAt;
    void sendHeld(nextLetter(held)).then((sent) => sent && refreshChat());
  }, [held, modelAvailable, officerBusy]);
  // The officer's own first turn: one, on the empty first thread, when the model is ready. The same request id on
  // every return, window or retry, so the inbox holds one opening and the model is asked once.
  const readiness = officerReadiness({ directory, canLink, paused });
  const openingRef = useRef<{ key: string; run: Promise<string> } | undefined>(undefined);
  const openOfficerTurn = async (): Promise<string> => {
    const userId = server?.session.user?.id;
    if (!mira || seat !== "present" || !userId || !inbox || !subscription) return "";
    if (!mayOpenOfficer({ ready: readiness.ready, thread: mission.thread, confirmed, lines: 0, held: !!held, typed: false, opening: officerBusyRef.current })) return "";
    const key = JSON.stringify([userId, mira.id, subscription.id, subscription.profileId, subscription.machineId, mission.serial]);
    if (openingRef.current?.key === key) return openingRef.current.run;
    officerBusyRef.current = true;
    setOfficerBusy(true);
    const run = (async () => {
      try {
        const skillBlocks = await fetchAgentSkillInstructions(mira.id, "en");
        const instructions = officerInstructions(agentPrompt(mira, "en"), skillBlocks);
        const { letters } = await inbox.page(mira.id, { limit: 100 });
        const firstTurn = openingRequestId(mira.id, userId, releasedOpening(letters, userId));
        const openingId = mira.memoryResetAt ? firstTurn + "-" + mira.memoryResetAt : firstTurn;
        const reply = await mission.open(
          (prompt, history, visible) =>
            deliverOfficerMission({
              id: openingId,
              opening: true,
              recipientId: mira.id,
              prompt,
              visible,
              history,
              senderId: userId,
            }),
          instructions,
        );
        if (reply.trim()) refreshChat();
        return reply.trim();
      } catch {
        openingRef.current = undefined;
        return "";
      } finally {
        officerBusyRef.current = false;
        setOfficerBusy(false);
      }
    })();
    openingRef.current = { key, run };
    return run;
  };
  // A model that becomes ready lets the empty chat be read again, so the opening is asked then and not before.
  useEffect(() => {
    if (readiness.ready) refreshChat();
  }, [readiness.ready]);
  useEffect(() => {
    const userId = server?.session.user?.id;
    if (!userId || !mira || seat !== "present" || !readiness.ready || officerBusy) return;
    // Before approval a letter of the mission waits for its thread to be resumed; after it there is none to wait for.
    if (!confirmed && !mission.thread && due.some((letter) => letter.requestId.startsWith("mission_"))) return;
    if (triedDueRef.current === due || !due.some((letter) => !sentRef.current.has(letter.requestId))) return;
    triedDueRef.current = due;
    void handOverDue(userId);
  }, [due, readiness.ready, officerBusy, confirmed, !!mission.thread]);
  const restoreState = {
    inbox,
    readHistory: !canLink && server?.session.user ? readDirectHistory : undefined,
    mission,
    directory,
    confirmed,
    owner,
    canLink,
    server,
    officerId: mira?.id,
    officerGone: seat === "gone",
    sanitizeProjectToolReply: readReply,
    open: openOfficerTurn,
    queue: applyQueue,
    held,
  };
  const restoreRef = useRef(restoreState);
  restoreRef.current = restoreState;
  const waitNote = (id: string) => capWait(directory, id, language);
  // The officer's chat holds only what was said; its first turn is the model's own (`open`).
  const loadConversation = useCallback((id: string) => loadChatOf(id, () => restoreRef.current), []);

  const actions =
    mission.thread && (mission.thread.plan || confirmed) ? (
      <div className={styles.discussion}>
            {mission.thread.plan && (
              <Button
                variant="primary"
                disabled={officerBusy}
                onClick={() => mission.review(true)}
              >
                {mission.text.review}
              </Button>
            )}
            <Button
              variant="ghost"
              onClick={() => {
                // The closed plan stays closed: the server keeps that, not this tab.
                if (comms.plan && mira) void closePlan(mira.id, comms.plan.id);
                mission.stop();
              }}
            >
              {mission.text.cancel}
            </Button>
      </div>
    ) : board.draft ? (
      <div className={styles.discussion}>
        <Button variant="primary" onClick={() => setPreviewBoard(true)}>
          {t.showBoard}
        </Button>
        <Button variant="ghost" onClick={board.discard}>
          {t.cancel}
        </Button>
      </div>
    ) : undefined;
  const renderMemberTools = useCallback(
    (member: Member) =>
      canLink && member.kind === "agent" && !member.excluded ? (
        <MemberTools
          member={member}
          directory={directory}
          paused={paused}
          inbox={inbox}
        />
      ) : null,
    [canLink, directory, paused, inbox],
  );
  const renderMemberLife = useCallback(
    (member: Member) =>
      member.kind === "agent" && hasPerson(life.snapshot, member.id) ? (
        <Life
          id={LIFE_ID}
          endpoint={LIFE_ENDPOINT}
          life={life.snapshot}
          memberId={member.id}
          directory={directory}
          owner={owner}
          paused={paused}
          onChange={life.accept}
        />
      ) : null,
    [life.snapshot, life.accept, directory, owner, paused],
  );
  const loadRuntime = useCallback(
    async (account: Connection, id: string, signal: AbortSignal) => {
      if (!canLink || !account.profileId || account.machineId !== "local") return {};
      return runtimeFacts(account.profileId, id, signal);
    },
    [canLink],
  );
  const loadModels = useCallback(
    async (account: Connection, signal: AbortSignal): Promise<ModelOption[]> => {
      if (!canLink) return [];
      return listModels(backend(account.machineId), account, signal);
    },
    [canLink],
  );
  const loadTokens = useCallback(
    async (account: Connection, signal: AbortSignal) => readTokens(backend(account.machineId), account, signal),
    [],
  );
  const hiringPorts = {
    list: loadModels,
    decide: (id: string, prompt: string, name: string, signal: AbortSignal) => {
      const request = stableRequestId("hire", officerId, id, name);
      return awaitDecision(officerId,request,signal,()=>deliverDirect({
        id: request,
        recipientId: officerId,
        entry: t.hiring + " · " + name,
        instructions: prompt,
        history: [],
        senderId: server?.session.user?.id,
        scope: "plan:hire:" + id,
        source: "plan",
        signal,
      }));
    },
  };

  function sendChat(
    uid: string,
    body: string,
    log: Array<{ who: "me" | "mira"; body: string }>,
    waitingId?: string,
    told?: (receipt: Receipt) => void,
  ): Promise<string> {
    const gate = chatGate(directory, uid, { paused, canLink });
    if (!gate.ok) return Promise.reject(Error(t[gate.reason]));
    const history = historyFromLog(log);
    const scope = directScope(server?.session.user?.id);
    const attempt = { kind: "chat" as const, recipient: uid, scope };
    // A letter that waits in the queue keeps the id it was accepted under, and its attempt is closed by its sender.
    const reqId = markSent(waitingId ?? stableRequestId("chat", uid, attemptTurnKey({ read, save }, { ...attempt, text: body }, nextTurnKey), body));
    const isOfficer = Boolean(mira && uid === mira.id);
    const canUseProjectTools = Boolean(
      isOfficer && confirmedTitle(purpose, confirmed) && canLink && !paused,
    );
    const moduleTurn = Boolean(canUseProjectTools && projectToolChat.isModuleRequest(body));
    const toolsPrompt = moduleTurn
      ? projectToolChat.promptBlock
      : confirmedTitle(purpose, confirmed)
        ? joinPrompts(
            meetingToolPrompt(directory, "en", uid),
            scheduleToolPrompt(language),
            canUseProjectTools ? projectToolChat.initiativePromptBlock : "",
            isOfficer ? goalContinuationRule(directory) : "",
          )
        : "";
    // The attempt closes once, so a late answer never closes the attempt of the next letter.
    let closed = false;
    const close = () => {
      if (!closed && !waitingId) attemptAnswered({ read, save }, attempt);
      closed = true;
    };
    // The officer's chat waits for the answer; with anyone else the field is free once the letter is in the box,
    // where it shows the clock: "delivered" is said only when it has reached the agent.
    const onTaken = isOfficer ? undefined : () => {
      close();
      told?.("deferred");
    };
    const send = (instructions: string) =>
      deliverDirect({
        id: reqId,
        onTaken,
        recipientId: uid,
        entry: body,
        history,
        instructions: joinPrompts(instructions, toolsPrompt),
        senderId: server?.session.user?.id,
        scope,
        source: "captain",
      });
    const run = deliverLetter({
      recipientId: uid,
      requestId: reqId,
      scope,
      inbox,
      told,
      onSaved: close,
      run: () => (!moduleTurn && isOfficer && confirmed ? board.discuss(send, t.invalidBoard) : send("")),
    }).then((answer) => {
      close();
      return answer;
    });
    if (!confirmedTitle(purpose, confirmed)) return run;
    return run.then(async (answer) => {
      if (isOfficer && confirmed) {
        const modReply = await projectToolChat.handleAssistantReply(answer, body);
        if (modReply.handled) return modReply.text;
      }
      const parsed = parseChatAction(answer, directory, uid, body, reqId);
      const answer2 = chatAnswer(parsed, t);
      if (answer2.consent) {
        setConsentError("");
        setPendingConsent(answer2.consent);
      }
      return answer2.text;
    });
  }

  const sendDirectChat = (id: string, text: string, log: Array<{ who: "me" | "mira"; body: string }>, told?: (receipt: Receipt) => void) =>
    sendChat(id, text, log, undefined, told);
  const officerRevision = `${mission.serial}:${chatVersion}`;
  const comms = useCommsHost({ canLink, server, mira, workId, bridgeContacts, groups, selectWorkId, closeMeeting, sendChat: sendDirectChat, officerReply: missionReply, actions,
    officerText: readReply, paused, connect: address.connect, officerRevision, inbox });
  // The plan the officer showed in the talk, wherever it was asked from, becomes the card to look at and approve.
  useEffect(() => {
    if (comms.plan && !confirmed) mission.take(comms.plan);
  }, [comms.plan?.id, comms.plan?.go, mission.serial, hasMissionThread, officerBusy, confirmed]);
  const { officerReply } = comms;
  function openAgentChat(id: string) {
    // Named anew: a narrow chat left on its list shows the talk again.
    flushSync(() => selectWorkId(undefined));
    comms.workChat.onSelectThread({ kind: "direct", id });
    go("chat");
  }
  function openAgentTerminal(id: string, from: typeof terminalFrom) {
    openTerminal(id);
    setTerminalFrom(from);
    go("terminal");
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
    <>
      {server && world === true && (
        <HullPinGate
          enabled={hosted && owner}
          owner={owner}
          paused={paused}
          onResume={clock.canControl ? () => clock.request(false) : undefined}
          finalizeRequired={Boolean(server && !server.goal())}
          checkName={(typed) => normalise({ name: typed, motion: true })?.name}
          onBlockingChange={setHullGateOpen}
          onPinned={async (_state, shipName) => {
            if (!server) return;
            const nextName = shipNameOf(shipName, settings.name);
            if (!server.goal()) {
              const crew = keepHidden(server.crew(), namedCrew(directory, server.session, language));
              await server.start({
                crew,
                goal: goalRecord(purpose, nextName, false),
                work: server.assignments(purpose),
              });
              team(stored(crew));
              if (nextName !== settings.name) {
                configure((old) => ({ ...old, name: nextName }));
                save("settings", { ...settings, name: nextName });
              }
            }
          }}
        />
      )}
      {server && world === true && (
        <HullIntegrityBanner
          enabled={hosted}
          hidden={panel === "hulls" || hullGateOpen}
          onOpen={() => go("hulls")}
        />
      )}
      {world === false ? (
        <WorldlessNav
          className={styles.worldlessNav}
          page={panel}
          go={(page) => {
            openProfile(undefined);
            setPhoneDraft(undefined);
            setPanels([page]);
          }}
          labels={{ tasks: t.tasks, chat: t.chat, crew: t.crew, settings: t.settings }}
          unread={comms.unread}
        />
      ) : world === undefined ? null : (
      <Bridge
        connectSubscription={!connected && canLink ? () => go("add") : undefined}
        account={
          server?.session.user ? { name: server.session.user.name, owner, logout } : undefined
        }
        firstOfficer={{ reply: officerReply, action: actions, serial: mission.serial, revision: officerRevision }}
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
        onCrewHold={owner && server ? life.hold : undefined}
        paused={clock.paused}
        setPaused={clock.request}
        flightStarted={inFlight}
        elapsedSeconds={inFlight ? clock.seconds : 0}
        canPause={inFlight && clock.canControl}
        meetingIds={meetingIds}
        voice={canLink && server?.session.user ? bridgeVoice : undefined}
        sendVoice={voiceTo({ officerId: mira?.id, officerReply, reply: comms.reply })}
        onProfile={(id) => {
          closeMeeting();
          openProfile(id);
          setPanels(["crew"]);
        }}
        onTerminal={(id) => openAgentTerminal(id, "chat")}
        contacts={bridgeContacts}
        deckContacts={bridgeContacts}
        rosterIds={rosterIds}
        onRoster={onRoster}
        onExit={(id) => {
          const next = [...dismissed, id];
          save("dismissed", next);
          discharge(next);
        }}
        onExclude={owner && server ? exclusion.request : undefined}
        posts={posts}
        assign={assign}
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
        navigate={(page) => {
          openProfile(undefined);
          setPhoneDraft(undefined);
          yard.toggle(false);
          setPanels([page]);
        }}
        leave={close}
        intent={intent}
        onChat={address.onChat}
        motion={settings.motion}
        workingIds={workingIds}
        duty={!connected ? "offline" : "work"}
        notice=""
        summary={() => (
          <Goals
            goal={project}
            board={activeBoard}
            paused={paused}
            onDiscuss={owner ? discuss : undefined}
            onOverview={showOverview ? () => {
              closeMeeting();
              yard.toggle(false);
              setPanels(["dashboard"]);
            } : undefined}
          />
        )}
        radio={() => <Sound paused={paused} />}
        reply={(value) => {
          if (paused) return Promise.reject(Error(t.paused));
          if (!owner) return Promise.reject(Error(t.noAccess));
          if (!mira || !subscription || !canLink) return Promise.reject(Error(t.offline));
          const scope = directScope(server?.session.user?.id);
          const attempt = { kind: "direct" as const, recipient: mira.id, scope };
          const id = stableRequestId("direct", mira.id, attemptTurnKey({ read, save }, { ...attempt, text: value }, nextTurnKey), value);
          return deliverLetter({
            recipientId: mira.id,
            requestId: id,
            scope,
            inbox,
            onSaved: () => attemptAnswered({ read, save }, attempt),
            run: () =>
              deliverDirect({
                id: markSent(id),
                recipientId: mira.id,
                entry: value,
                history: [],
                senderId: server?.session.user?.id,
                scope,
                source: "captain",
              }),
          }).then((answer) => (attemptAnswered({ read, save }, attempt), answer));
        }}
      />
      )}
      {clock.dialog}
      {(workOpened || meeting) && (
        <div hidden={panel !== "chat"}>
          <Window title={t.chat} onClose={() => { if (panel === "chat") close(); }} back={panel === "chat" && overCard ? back : undefined}>
            <WorkChat
              key={comms.key + resetVersion}
              visible={panel === "chat"}
              contacts={bridgeContacts}
              onTerminal={(id) => openAgentTerminal(id, "messenger")}
              onProfile={(id) => { openProfile(id); go("crew"); }}
              onExclude={owner && server ? exclusion.request : undefined}
              onConnect={() => go("add")}
              loadConversation={loadConversation}
              {...comms.workChat}
              waitNote={waitNote}
              meeting={meeting ? (
                <TeamLog
                  directory={directory}
                  task={meeting.task}
                  goal={confirmedTitle(purpose, confirmed)}
                  paused={paused}
                  media={comms.workChat.media}
                  visible={panel === "chat"}
                  deliver={canLink ? deliverMeeting : undefined}
                  profiles={contacts}
                  leaderIds={leaderIds}
                  coordinatorId={mira?.id}
                  initialIds={meeting.initialIds}
                  initialMessage={meeting.initialMessage}
                  initialMessageId={meeting.initialMessageId}
                  action={meeting.action}
                  onAction={() => {
                    setMeeting((prev) => (prev ? { task: prev.task } : undefined));
                  }}
                  onBack={closeMeeting}
                  onConnect={() => {
                    closeMeeting();
                    go("add");
                  }}
                  onParticipants={handleMeetingParticipants}
                />
              ) : undefined}
            />
          </Window>
        </div>
      )}
      {exclusion.dialog}
      {server && owner && <UpdateWindow />}
      {pendingConsent && (
        <ActionConsent
          key={pendingConsent.id}
          meetingIds={meetingIds}
          ports={consentPorts}
          proposal={pendingConsent}
          directory={directory}
          paused={paused}
          busy={consentBusy}
          error={consentError}
          onCancel={() => {
            if (consentBusy) return;
            setPendingConsent(undefined);
            setConsentError("");
          }}
          onConfirm={confirmConsent}
        />
      )}
      {projectToolChat.pending && (
        <Window
          title={projectToolChat.pending.tool.name}
          onClose={projectToolChat.dismissPending}
          size="medium"
        >
          <ProjectToolProposalDialog
            // A newer proposal starts without the consent and the code of the one before it.
            key={`${projectToolChat.pending.tool.id}:${projectToolChat.pending.version}`}
            proposal={projectToolChat.pending}
            paused={paused}
            busy={projectToolChat.busy}
            onRetryTrial={() => void projectToolChat.retryTrial()}
            onActivate={(consent) => void projectToolChat.activatePending(consent)}
            onReject={() => void projectToolChat.rejectPending()}
            onDismiss={projectToolChat.dismissPending}
          />
        </Window>
      )}
      {!panel && !meeting && bar}
      {feedback && !showGuide && (
        <button className={styles.feedback} onClick={() => inform("")}>
          <Notice error>{feedback}</Notice> ×
        </button>
      )}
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
      {mission.visible && mission.thread?.plan && (
        <Window size="intro" title={t.brief} onClose={() => mission.review(false)}>
          <Review
            {...mission.reviewProps}
            disabled={paused || !owner || !connected}
            canRun={canLink}
            plan={mission.thread.plan}
            team={directory}
            onAccept={accept}
            onBack={() => mission.review(false)}
          />
        </Window>
      )}
      {previewBoard && board.draft && (
        <Window title={board.draft.label || t.dashboard} onClose={() => setPreviewBoard(false)}>
          <div className={styles.boardReview}>
            <div>
              <Button onClick={() => setPreviewBoard(false)}>{t.discuss}</Button>
              <Button variant="primary" disabled={paused} onClick={() => void approveBoard()}>
                {t.applyBoard}
              </Button>
            </div>
            <Overview goal={project} board={board.draft} />
          </div>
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
                value={settings}
                characterDecisions={directory.characterDecisions}
                onCharacterDecisions={canLink ? enabled => commitDirectory({...directory, characterDecisions:enabled}) : undefined}
                onSave={(next) =>
                  saveSettings(next, {
                    serverOwned: !!server && owner,
                    saveName: (name) => settings.name === name ? Promise.resolve(true) : saveGoal(purpose, name),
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
              <Assignments
                {...address.task}
                directory={directory}
                items={items}
                goal={confirmedTitle(purpose, confirmed)}
                subgoals={purpose.subgoals}
                onTalk={workConversation}
                onSendToPhone={server?.session.user ? openTaskPhone : undefined}
                onGoal={
                  owner
                    ? (selected?: Subgoal) => beginConversation(purpose.title || undefined, selected)
                    : undefined
                }
                paused={paused}
                onRun={canLink ? execution.run : undefined}
                onReturn={canLink ? execution.run : undefined}
                onMeeting={canLink ? (task) => openMeeting(task.ownerIds, { task }) : undefined}
                owner={owner}
                canAttach={canLink}
                retryHandIn={canLink ? retryHandIn : undefined}
                onSave={editItems}
              />
            )}
            {(shownPanel === "crew" || shownPanel === "add") && (
              <>
                {projectSkillsError && owner && <Notice>{t.skillsLoadFailed}</Notice>}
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
                  onChange={owner ? updateTeam : undefined}
                  onInvite={owner ? () => go("invite") : undefined}
                  phonePanel={server?.session.user ? <Phones paused={paused} /> : undefined}
                  loadModels={canLink ? loadModels : undefined}
                  periodLabel={periodLabel}
                  loadTokens={canLink ? loadTokens : undefined}
                  loadRuntime={canLink ? loadRuntime : undefined}
                  machineDetail={(id) => id !== "local" && server?.session.user && (
                    <Machines detailId={id} onChange={install} onResources={receiveResources} agents={directory.members} people={server.session.members} />
                  )}
                  machinePanel={
                    server?.session.user ? (
                      <Machines
                        local={localMachine(directory)}
                        ensureAddress={ensureAddress}
                        installerOrigin={import.meta.env.VITE_HORNHOOF_KIT_ORIGIN}
                        onChange={install}
                        onResources={receiveResources}
                        agents={directory.members.map(({ id, name }) => ({ id, name }))}
                        people={server.session.members}
                      />
                    ) : undefined
                  }
                  canLink={canLink}
                  onLive={canLink ? live : undefined}
                  onSignIn={canLink ? signInAgain : undefined}
                  onDeleteSignIn={canLink && owner ? deleteSignIn : undefined}
                  onTerminal={(id) => openAgentTerminal(id, "profile")}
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
                hosted={hosted}
              />
            )}
            {shownPanel === "awakening" && (
              <Awakening
                paused={paused}
                owner={owner}
                hosted={hosted}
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
                    refreshKey={toolsRefreshKey}
                    onMutated={projectToolChat.refresh}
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
            placement="page"
            channel={liveTerminal}
            onState={setup.onState}
            memberId={terminalId}
            directory={directory}
            paused={paused}
            returnTo={terminalFrom === "profile" ? "profile" : "chat"}
            onBack={() => terminalFrom === "chat" ? talk({ view: "talk", id: terminalId }) : back()}
            onConnect={() => setPanels(["crew"])}
            clients={clientUpdates}
            onSignIn={signInFor(directory, terminalId, canLink, signInAgain)}
          />
        </TerminalPage>
      )}
    </>
  );
}
