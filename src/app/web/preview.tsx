import Phones from "../../slices/phones/ui/web/view";
import { useState, useEffect, useMemo, useRef, useCallback } from "react";
import {
  ChartNoAxesCombined,
  Activity,
  Flag,
  Target,
  Globe,
  Users,
  LayoutDashboard,
} from "lucide-react";
import { useCopy, useLocale } from "#locale";
import { Button, CutFrame, Notice, Window } from "#controls";
import { listModels, useUsage, withNoTelemetry, ProviderLink } from "../../slices/providers/ui/web";
import { backend } from "./route";
import CanonApproval from "../../slices/canon-approval/ui/web";
import Settings, { StorageAlert, config, startingSettings } from "../../slices/settings/ui/web";
import { useExecution } from "./execution";
import { useQuietStatus } from "../../platform/web/ui/status";
import { words } from "./words";
import Crew, { agentPrompt, skillIds, skillLibraryOptions, PROVIDER_NAMES, providerId, activeAccount, confirmSubscription, staffPlan, galleryCast, localizeTeam, leaders, FirstConnection, savedTeam, saveTeam, profileChanged, startingCrew, chatGate, isConnectedMember, renameCaptain, captainOf, connectedAgent, localMachine, namesById, onAccount, OFFICER_ID, reachable, firstAgentId, officerOf, dismissedIds, goneIds, rosterOf, namedCrew, buildHostContacts, useExclusion, moveMember } from "../../slices/crew/ui/web";
import Departments, { fetchDepartments } from "../../slices/departments/ui/web";
import ProjectTools, { type SandboxSnapshot } from "../../slices/project-tools/ui/web";
import { listProjectSkillBlocks, type ProjectSkillBlock } from "../../slices/skills/ui/web";
import { portraitUrl } from "../../platform/web/portrait";
import { type Project } from "./project";
import { currentPurpose } from "./expedition";
import { earnedMaterials, localLedger, mayLaunch, phoneText, saveTasks, taskWords } from "../../slices/assignments/ui/web";
import Membership, { updateProfile } from "../../slices/membership/ui/web";
import Machines, { allOffline, keepMachines, listingInterval, listMachines } from "../../slices/machines/ui/web";
import PublicLink from "../../slices/public-link/ui/web/view";
import { Review, useMission, invitation, proposalSchema } from "../../slices/first-officer/ui/web";
import { useCompanyClock } from "../../slices/control/ui/web";
import { proposeScheduleIntent } from "../../slices/schedules/ui/web";
import { directScope, historyFromLog, joinPrompts, resolveRecipient } from "../../slices/inbox/ui/web";
import TeamLog, { keepParticipants, consentWords, type MeetingSession, meetingSession, planConsent, meetingToolPrompt, chatAnswer } from "../../slices/team-log/ui/web";
import type {
  Brief,
  Connection,
  Member,
  Subgoal,
  WorkItem,
  Directory,
  Machine,
  ModelOption,
} from "@contract";
import {
  Bridge,
  readFlightSeconds,
  people,
  Sound,
  portraits as sheet,
  type Sailor,
  readPosts,
  sampleHash,
  withPost,
  Life,
  LIFE_ID,
  Signals,
  Pathfinding,
  Hulls,
  Ark,
  Awakening,
  readPendingHullDraft,
  HullIntegrityBanner,
  HullPinGate,
} from "./world";
import styles from "./preview.module.css";

import { boardProposalKey, boardShown, confirmedTitle, hasStarted, isConfirmed, startTitle, overviewShown, boardWords, goalOf, goalRecord as buildGoalRecord, lastTitle, purposeAfterBrief, remember, savePurpose, type Purpose } from "../../slices/goals/ui/web";
import Goals, { Overview, hasActivity, type Goal, useBoardProposal } from "../../slices/goals/ui/web";
import { sendLive } from "./liveTerminal";
import Terminal, { useLiveTerminal } from "../../slices/terminals/ui/web";
import { useWorkshop } from "./Workshop";
import { hasPerson, LIFE_ENDPOINT, useLife } from "../../slices/life/ui/web";
import { guideStep, Intro, opensGuide, shipNameOf, type Profile } from "../../slices/welcome/ui/web";
import Vault from "../../slices/vault/ui/web/view";
import Skills, { fetchAgentSkillInstructions } from "../../slices/skills/ui/web";
import Research from "../../slices/research/ui/web/view";
import Assignments from "../../slices/assignments/ui/web";
import { read, save } from "#storage";
import { type Panel } from "./panel";
import { parseChatAction, scheduleToolPrompt } from "./actions";
import { createTurnKeyGenerator, stableRequestId } from "../../slices/inbox/ui/web";
import { canShowPreparePlan, blockedOnly, planSchemaFor, bubbles, conversationOf, hasMissionButtons, isDialogue, mayAutoStart, mayRestoreThread, officerWords, mayOpenOfficer, mayShowConversation, officerInstructions, prepareGate } from "../../slices/first-officer/ui/web";
import { isConnectedAgent } from "../../slices/crew/ui/web";
import { ConsentDialog, type PendingConsent } from "../../slices/team-log/ui/web";
import { sanitizePublicHistory, useHostInbox, type HistoryEntry } from "./delivery";
import { usePatrol } from "../../slices/operations/ui/web";
import { MemberTools } from "./MemberTools";

const boardIcons = {
  chart: ChartNoAxesCombined,
  pulse: Activity,
  flag: Flag,
  target: Target,
  globe: Globe,
  people: Users,
  overview: LayoutDashboard,
};

type Intent = { view: "talk"; id?: string };

const portraits = portraitUrl(sheet);
const pictures: Record<string, string> = {
  tech: "0% 0%",
  diner: "50% 0%",
  engineer: "100% 0%",
  cook: "50% 50%",
  botanist: "100% 50%",
};

type Pending = { account: Connection; next: Directory; target?: string; embedded: boolean };

const patrolCrew = { skillIds, activeAccount };
const consentPorts = { activeAccount, isConnectedAgent, resolveRecipient };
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
  const install = useCallback((nodes: Machine[]) => {
    setRemotes((old) => keepMachines(old, nodes));
  }, []);

  const directory = useMemo(() => {
    const localized = localizeTeam(members, language);
    if (!canLink) return localized;
    return reachable(localized, remotes);
  }, [canLink, language, members, remotes]);
  const [purpose, update] = useState(() =>
    currentPurpose(server, startTitle(!!server, saved, lastTitle)),
  );
  const [panels, setPanels] = useState<Panel[]>(() =>
    opensGuide(owner, started, location.hash)
      ? ["start"]
      : server && location.hash === "#canon"
        ? ["canon"]
        : [],
  );
  const panel = panels.at(-1);
  const listingMachines = panel === "crew" || panel === "add";
  const rosterDirectory = useUsage(directory, canLink && panel === "crew" && remotes !== undefined, backend);
  useEffect(() => {
    if (!canLink) return;
    const controller = new AbortController();
    const refresh = async () => {
      try {
        const nodes = await listMachines(controller.signal);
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
  }, [canLink, install, listingMachines]);

  const [initialElapsed] = useState(readFlightSeconds);
  const clock = useCompanyClock({ hosted, owner, initialElapsed, started });
  const paused = clock.paused;
  const execution = useExecution({ server, directory, purpose, confirmed, paused, update });
  const { inbox, deliverDirect, deliverOfficerMission, deliverMeeting } = useHostInbox({
    enabled: canLink,
    paused,
    directory,
    execution,
  });

  const [working, setWorking] = useState(false);
  const [hullGateOpen, setHullGateOpen] = useState(false);
  const [profileId, openProfile] = useState<string>();
  const [phoneDraft, setPhoneDraft] = useState<string>();
  const [terminalId, openTerminal] = useState(
    () => firstAgentId(members),
  );
  // F76: the terminal returns to where it was opened from; the card stays mounted under it.
  const [terminalFrom, setTerminalFrom] = useState<"chat" | "profile">("chat");
  const [intent, dispatch] = useState<Intent>();
  const [meeting, setMeeting] = useState<MeetingSession>();
  const [meetingIds, setMeetingIds] = useState<readonly string[]>([]);
  // Success is a quiet status kept apart from errors; it clears itself and on navigation.
  const [status, announce] = useQuietStatus(`${panel ?? ""}|${meeting ? "meeting" : ""}`);
  const [pendingConsent, setPendingConsent] = useState<PendingConsent>();
  const [consentBusy, setConsentBusy] = useState(false);
  const [consentError, setConsentError] = useState("");
  const [officerBusy, setOfficerBusy] = useState(false);
  const [prepareNote, setPrepareNote] = useState<{ text: string; error: boolean }>();
  const [prepareBlocked, setPrepareBlocked] = useState<string>();
  const nextTurnKey = useRef(createTurnKeyGenerator()).current;
  const officerBusyRef = useRef(false);
  const prepareInflightRef = useRef(false);
  const prompted = useRef(false);
  const typedRef = useRef(0);
  const openingRef = useRef<{ key: string; run: Promise<string> } | undefined>(undefined);

  const handleMeetingParticipants = useCallback((ids: readonly string[]) => {
    setMeetingIds((prev) => keepParticipants(prev, ids));
  }, []);

  const closeMeeting = useCallback(() => {
    setMeeting(undefined);
    setMeetingIds((prev) => (prev.length ? [] : prev));
  }, []);

  const go = (page: Panel) => {
    closeMeeting();
    setPanels((old) => (old.at(-1) === page ? old : [...old, page]));
  };
  const back = () => setPanels((stack) => stack.slice(0, -1));
  // The window under an open terminal: only the crew card stays mounted there, so its draft survives (F76).
  const shownPanel = panel === "terminal" ? (panels.at(-2) === "crew" ? "crew" : undefined) : panel;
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
  const [skillsVersion, setSkillsVersion] = useState(0);
  const bumpSkills = useCallback(() => setSkillsVersion((n) => n + 1), []);
  const [departmentNames, setDepartmentNames] = useState<string[]>([]);
  const skillLibrary = useMemo(
    () => [...projectSkills, ...skillLibraryOptions(language)],
    [language, projectSkills],
  );
  const mission = useMission(directory, skillLibrary);
  const hasMissionThread = Boolean(mission.thread);
  useEffect(() => {
    if (!server || !owner) {
      setProjectSkills([]);
      setProjectSkillsError(false);
      setDepartmentNames([]);
      return;
    }
    const ctrl = new AbortController();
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
  }, [server, owner, hasMissionThread, shownPanel, skillsVersion]);
  useEffect(() => {
    if (!server || !owner || server.session.external) return;
    const ctrl = new AbortController();
    void fetchDepartments(ctrl.signal)
      .then((state) => {
        if (!ctrl.signal.aborted) setDepartmentNames(state.departments.map((d) => d.name));
      })
      .catch(() => {
        // Keep the last loaded department names on transient failure.
      });
    return () => ctrl.abort();
  }, [server, shownPanel]);
  const missionSerialRef = useRef(mission.serial);
  missionSerialRef.current = mission.serial;
  const missionActiveRef = useRef(hasMissionThread);
  missionActiveRef.current = hasMissionThread;
  const mira = officerOf(directory);
  const subscription = activeAccount(directory, mira);
  const connected = !!subscription;
  useEffect(() => {
    setPrepareNote(undefined);
    typedRef.current = 0;
  }, [mission.serial, hasMissionThread]);
  useEffect(() => {
    if (mayAutoStart({ canLink, connected, confirmed, started, prompted: prompted.current, hasThread: !!mission.thread, panelOpen: !!panel })) {
      prompted.current = true;
      mission.start();
      dispatch({ view: "talk", id: OFFICER_ID });
    }
  }, [started, confirmed, connected, panel, canLink]);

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
  const BoardIcon = boardIcons[activeBoard.glyph] ?? LayoutDashboard;
  const items = purpose.tasks;
  const life = useLife(!!server);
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
  const [dismissed, discharge] = useState<readonly string[]>(() => {
    return dismissedIds(read("dismissed"));
  });
  // Who is no longer aboard: excluded on the server (F76, every device) or gone through the 3D airlock.
  const gone = useMemo(() => goneIds(directory, dismissed), [directory, dismissed]);
  const patrol = usePatrol({ enabled: canLink, paused, directory, dismissed: gone, crew: patrolCrew });
  const [posts, setPosts] = useState(() => readPosts(read("assignments")));
  const assign = (id: string, room?: number) => {
    const next = withPost(posts, id, room);
    save("assignments", next);
    setPosts(next);
  };
  const rosterIds = useMemo(() => rosterOf(directory, gone), [directory, gone]);
  const leaderIds = useMemo(() => leaders(directory.members), [directory.members]);
  const exclusion = useExclusion({
    directory,
    owner,
    server,
    newRequestId: (id) => stableRequestId("exclude", id, nextTurnKey(), id),
    excluded: (id) => {
      if (panel === "terminal" && terminalId === id) back();
    },
  });
  const { contacts, bridgeContacts, workingIds } = buildHostContacts({
    directory,
    roster,
    items,
    runningTaskId: execution.running,
    dismissed: gone,
    labels: { off: t.off, away: t.away, board: t.board },
    artOnly,
    fallbackPortrait: artOnly ? { sheet: portraits, pictures } : undefined,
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
  const board = useBoardProposal(
    project,
    activeBoard,
    boardProposalKey(confirmed, mira ? subscription : undefined, mira ? skillIds(mira) : undefined),
  );
  const [previewBoard, setPreviewBoard] = useState(false);
  async function approveBoard() {
    if (!board.draft || !canLink || paused || !confirmed) return;
    const next = { ...purpose, board: board.draft };
    if (server && !(await server.putGoal(goalRecord(next)))) {
      inform(t.failed);
      return;
    }
    if (!server) remember(next);
    update(next);
    board.discard();
    setPreviewBoard(false);
  }
  const reload = useRef({ receive, language });
  reload.current = { receive, language };
  useEffect(() => {
    // The card under an open terminal keeps its member (F76).
    if (panel !== "crew" && !(panel === "terminal" && panels.at(-2) === "crew")) openProfile(undefined);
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

  const publicLink = canLink ? <PublicLink onUrl={setPublicUrl} /> : undefined;
  const goalRecord = (next: Purpose, name = settings.name, done = started, approved = confirmed) =>
    buildGoalRecord(next, name, done, approved);
  function saveGoal(next: Purpose, name = settings.name): Promise<boolean> {
    return savePurpose(server, next, goalRecord(next, name));
  }
  function editItems(tasks: WorkItem[]) {
    saveTasks({ server, purpose, tasks, update, remember, collect });
  }
  function updateTeam(input: Directory) {
    if (paused) return;
    const data = withNoTelemetry(input);
    team(data);
    saveTeam(server, data);
  }
  function openMeeting(ids?: readonly string[], options?: Omit<MeetingSession, "initialIds">) {
    if (!canLink) return;
    close();
    yard.toggle(false);
    setMeeting(
      meetingSession(directory, ids, options, activeAccount, (guests) =>
        stableRequestId("gather", guests, nextTurnKey(), ""),
      ),
    );
  }
  function openTaskMeeting(task: WorkItem) {
    openMeeting(task.ownerIds, { task });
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
    mission.start(parent, selected);
    dispatch({ view: "talk", id: OFFICER_ID });
  }
  function discuss() {
    if (!connected) {
      go("add");
      return;
    }
    if (!confirmed && !mission.thread) mission.start();
    talk({ view: "talk", id: OFFICER_ID });
  }
  function live(_provider: string, data: Directory, account: Connection, target?: string) {
    if (!canLink) return;
    if (!providerId(account.provider)) {
      inform(t.unavailable);
      return;
    }
    setPending({ account, next: withNoTelemetry(data), target, embedded: panel === "start" });
    if (panel !== "start") go("provider");
  }
  async function saveProfile(value: Profile) {
    if (server) {
      const user = server.session.user!;
      if (profileChanged(user, value)) {
        server.session = await updateProfile({ name: value.name, email: value.email });
      }
      const crew = namedCrew(directory, server.session, language);
      await server.start({ goal: goalRecord(purpose, value.ship), crew });
      team(crew);
    } else
      updateTeam(renameCaptain(directory, value.name));
    configure((old) => ({ ...old, name: value.ship }));
    save("settings", { ...settings, name: value.ship });
  }
  async function finish(data: Directory, ask: boolean) {
    if (working) return;
    setWorking(true);
    inform("");
    try {
      if (server) {
        await server.start({
          crew: data,
          goal: goalRecord(purpose, settings.name, true),
          ...(!server.work() ? { work: server.assignments(purpose) } : {}),
        });
      } else {
        save("directory", data);
        save("started", true);
      }
      team(data);
      markStarted(true);
      close();
      if (ask && !confirmed) {
        prompted.current = true;
        mission.start();
        dispatch({ view: "talk", id: OFFICER_ID });
      } else if (ask) dispatch({ view: "talk", id: OFFICER_ID });
    } catch {
      inform(t.failed);
    } finally {
      setWorking(false);
    }
  }
  function linked(profileId: string) {
    if (!pending) return;
    const linked = confirmSubscription(pending.next, pending.account, profileId, language, pending.target);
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
      provider={PROVIDER_NAMES[providerId(pending.account.provider)!]}
      name={pending.account.name}
      onConnected={linked}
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
    const data = staffPlan(directory, brief, projectSkills);
    const next = purposeAfterBrief(purpose, items, brief, mission.thread.kind === "main");
    if (server)
      await server.start({
        crew: data,
        work: server.assignments(next),
        goal: goalRecord(next, settings.name, true, true),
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
  }

  async function confirmConsent() {
    if (!pendingConsent || consentBusy || paused || !canLink || !confirmed) return;
    const plan = planConsent(pendingConsent, directory, meetingIds, consentPorts);
    if (plan.kind === "unavailable") {
      setConsentError(t.unavailable);
      return;
    }
    setConsentBusy(true);
    setConsentError("");
    try {
      switch (plan.kind) {
        case "schedule": {
          const consent = pendingConsent as Extract<PendingConsent, { kind: "schedule" }>;
          await proposeScheduleIntent({
            requestId: consent.id,
            actorId: consent.actorId,
            targetAgentId: consent.actorId,
            userInstruction: consent.userInstruction,
            order: consent.order,
            minutes: consent.minutes,
            at: consent.at,
            timeZone: consent.timeZone,
          });
          setPendingConsent(undefined);
          inform("");
          announce(t.consentApplySchedule);
          break;
        }
        case "meeting":
          setPendingConsent(undefined);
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
          setPendingConsent(undefined);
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

  // Same inbox mechanic as the Inbox view's abandon: the blocked batch is marked
  // abandoned (kept in history), nothing is resent and no profile is called.
  async function unblockInbox() {
    if (!inbox || !mira || paused || !prepareBlocked || !canLink) return;
    try {
      await inbox.abandon(mira.id, { expectedLetterId: prepareBlocked });
      setPrepareBlocked(undefined);
      setPrepareNote({ text: t.unblocked, error: false });
    } catch {
      setPrepareNote({
        text: t.failed,
        error: true,
      });
    }
  }

  async function preparePlan() {
    const gate = prepareGate({
      hasThread: !!mission.thread,
      hasOfficer: !!mira,
      busy: officerBusyRef.current || prepareInflightRef.current,
      preparing: mission.preparing,
      canPrepare: mission.canPrepare,
      paused,
      linked: canLink && !!subscription,
    });
    if (gate === "skip") return;
    if (gate !== "go") {
      setPrepareNote({ text: gate === "paused" ? t.paused : t.unavailable, error: true });
      return;
    }
    if (!mission.thread || !mira || !subscription) return;
    setPrepareNote(undefined);
    setPrepareBlocked(undefined);
    prepareInflightRef.current = true;
    const turnKey = nextTurnKey();
    const serial = mission.serial;
    let attempted = "";
    const responseSchema =
      planSchemaFor(subscription.provider, mission.thread.kind, proposalSchema);
    try {
      const skillBlocks = await fetchAgentSkillInstructions(mira.id, language);
      const instructions = officerInstructions(agentPrompt(mira, language), skillBlocks);
      const reply = await mission.prepare(
        (prompt: string, history: readonly HistoryEntry[], visible: string) => {
          const publicInput = visible.trim() || mission.text.prepare;
          attempted = stableRequestId("prepare", mira.id, turnKey, publicInput);
          return deliverOfficerMission({
            id: attempted,
            recipientId: mira.id,
            prompt,
            visible: publicInput,
            responseSchema,
            history,
            senderId: server?.session.user?.id,
          });
        },
        instructions,
      );
      if (missionSerialRef.current !== serial || !missionActiveRef.current) return;
      const text = reply.trim();
      if (text) setPrepareNote({ text, error: false });
    } catch (error) {
      if (missionSerialRef.current !== serial || !missionActiveRef.current) return;
      setPrepareNote({
        text: error instanceof Error && error.message ? error.message : t.failed,
        error: true,
      });
      if (inbox) {
        const { blocked } = await inbox.page(mira.id, { limit: 1 }).catch(() => ({blocked: undefined}));
        if (missionSerialRef.current === serial && blockedOnly(blocked, attempted)) setPrepareBlocked(attempted);
      }
    } finally {
      prepareInflightRef.current = false;
    }
  }

  const officerReply =
    mission.thread && mira
      ? async (input: string) => {
          if (paused) throw Error(t.paused);
          if (!canLink || !subscription) throw Error(t.unavailable);
          setPrepareNote(undefined);
          const turnKey = nextTurnKey();
          typedRef.current += 1;
          const dialogue = isDialogue(confirmed, mission.thread);
          officerBusyRef.current = true;
          setOfficerBusy(true);
          try {
            const skillBlocks = await fetchAgentSkillInstructions(mira.id, language);
            const instructions = officerInstructions(agentPrompt(mira, language), skillBlocks);
            return await mission.reply(
              input,
              (prompt, history, visible) =>
                deliverOfficerMission({
                  id: stableRequestId("mission", mira.id, turnKey, visible),
                  dialogue,
                  recipientId: mira.id,
                  prompt,
                  visible,
                  history,
                  senderId: server?.session.user?.id,
                }),
              instructions,
            );
          } finally {
            officerBusyRef.current = false;
            setOfficerBusy(false);
          }
        }
      : undefined;
  const restoreState = {
    inbox,
    mission,
    directory,
    confirmed,
    owner,
    canLink,
    server,
    paused,
    language,
    t,
    deliver: deliverOfficerMission,
    officerId: mira?.id,
  };
  const restoreRef = useRef(restoreState);
  restoreRef.current = restoreState;
  // One opening per captain: the same request id across tabs and restarts, never retried here.
  const openOfficer = async (
    now: typeof restoreState,
    actor: Member,
    userId: string,
    serial: number,
  ): Promise<string> => {
    const cached = openingRef.current;

    const thread = now.mission.thread;
    const skillBlocks = now.canLink
      ? await fetchAgentSkillInstructions(actor.id, now.language)
      : "";
    const prompt = invitation(now.directory, now.language, officerInstructions(agentPrompt(actor, now.language), skillBlocks));
    if (
      !prompt ||
      !mayOpenOfficer(thread, {
        prompt,
        owner: now.owner,
        canLink: now.canLink,
        paused: now.paused,
        confirmed: now.confirmed,
        typed: typedRef.current,
      })
    )
      return "";
    const typed = typedRef.current;
    const account = activeAccount(now.directory, actor);
    if (!account || !account.profileId) return "";
    const key = JSON.stringify([userId, account.id, account.profileId, account.machineId, serial]);
    if (cached?.key === key) return cached.run;
    const taken = () => {
      const cur = restoreRef.current;
      return (
        cur.confirmed || cur.paused ||
        typedRef.current !== typed ||
        cur.mission.serial !== serial ||
        cur.inbox !== now.inbox ||
        !onAccount(cur.directory, actor.id, account)
      );
    };
    const run = (async () => {
      try {
        const reply = await now.deliver({
          id: stableRequestId("opening", actor.id, userId, ""),
          opening: true,
          recipientId: actor.id,
          prompt,
          visible: now.t.opening,
          history: [],
          senderId: userId,
        });
        const text = sanitizePublicHistory([{ role: "assistant", text: reply }])[0]?.text;
        if (!text) throw Error(now.t.openingFailed);
        return taken() ? "" : text;
      } catch (error) {
        if (!taken() && !(error instanceof Error && error.name === "AbortError"))
          inform(restoreRef.current.paused ? now.t.paused : now.t.openingFailed);
        return "";
      }
    })();
    openingRef.current = { key, run };
    return run;
  };
  const loadConversation = useCallback(
    async (id: string): Promise<Array<{ who: "mira" | "me"; body: string }>> => {
      const first = restoreRef.current;
      const user = first.server?.session.user;
      if (!first.canLink || !user || !first.inbox) return [];
      const actor = connectedAgent(first.directory, id);
      if (!actor) return [];
      const allowed = (now: typeof first) => mayShowConversation(id === now.officerId, now.mission.thread, now.confirmed);
      if (!allowed(first)) return [];
      const serial = first.mission.serial;
      const scope = directScope(user.id);
      try {
        const page = await first.inbox.page(id, { limit: 1, scope });
        const now = restoreRef.current;
        if (now.inbox !== first.inbox || !now.canLink || now.server?.session.user?.id !== user.id || now.mission.serial !== serial || !allowed(now)) {
          return [];
        }
        const lines = sanitizePublicHistory(conversationOf(page.conversation, user.id, scope));
        if (mayRestoreThread(id === now.officerId, !!now.mission.thread, now.owner, lines.length)) {
          now.mission.restore(lines, serial);
        }
        if (id === now.officerId && !lines.length) {
          const opened = await openOfficer(now, actor, user.id, serial);
          if (opened) return [{ who: "mira" as const, body: opened }];
        }
        return bubbles(lines);
      } catch {
        return [];
      }
    },
    [],
  );
  const canPrepareNow = canShowPreparePlan({
    hasThread: hasMissionThread,
    hasOfficer: !!mira,
    canLink,
    connected,
    paused,
    canPrepare: mission.canPrepare,
    preparing: mission.preparing,
    officerBusy,
  });
  const showMissionButtons = hasMissionButtons({
    thread: mission.thread,
    canPrepare: canPrepareNow,
    preparing: mission.preparing,
    confirmed,
  });
  const actions =
    mission.thread && (showMissionButtons || prepareNote) ? (
      <>
        {prepareNote && (
          <div
            className={styles.prepareNote}
            data-error={prepareNote.error || undefined}
            role={prepareNote.error ? "alert" : "status"}
          >
            <span>{prepareNote.text}</span>
            {prepareNote.error && prepareBlocked && (
              <Button variant="ghost" disabled={paused || !canLink} onClick={() => void unblockInbox()}>
                {t.unblock}
              </Button>
            )}
            <button
              type="button"
              className={styles.prepareClose}
              aria-label={t.dismiss}
              onClick={() => setPrepareNote(undefined)}
            >
              ×
            </button>
          </div>
        )}
        {showMissionButtons && (
          <div className={styles.discussion}>
            {canPrepareNow && (
              <Button variant="secondary" onClick={() => void preparePlan()}>
                {mission.text.prepare}
              </Button>
            )}
            {mission.preparing && (
              <span className={styles.preparing} role="status">
                {t.preparing}
              </span>
            )}
            {mission.thread.plan && (
              <Button
                variant="primary"
                disabled={mission.preparing || officerBusy}
                onClick={() => mission.review(true)}
              >
                {mission.text.review}
              </Button>
            )}
            {(confirmed || mission.thread.plan) && (
              <Button variant="ghost" onClick={mission.stop}>
                {mission.text.cancel}
              </Button>
            )}
          </div>
        )}
      </>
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
      canLink && isConnectedMember(directory, member) ? (
        <MemberTools
          member={member}
          directory={directory}
          paused={paused}
          inbox={inbox}
          onSkillsMutate={bumpSkills}
        />
      ) : null,
    [canLink, directory, paused, inbox, bumpSkills],
  );
  const renderMemberLife = useCallback(
    (member: Member) =>
      hasPerson(life.snapshot, member.id) ? (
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
  const loadModels = useCallback(
    async (account: Connection, signal: AbortSignal): Promise<ModelOption[]> => {
      if (!canLink) return [];
      return listModels(backend(account.machineId), account, signal);
    },
    [canLink],
  );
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
      {server && <StorageAlert owner={canLink} />}
      {server && (
        <HullPinGate
          enabled={hosted && owner}
          owner={owner}
          paused={paused}
          onResume={owner && clock.ready ? () => clock.request(false) : undefined}
          finalizeRequired={Boolean(server && !server.goal())}
          onBlockingChange={setHullGateOpen}
          onPinned={async (_state, shipName) => {
            if (!server) return;
            const nextName = shipNameOf(shipName, settings.name);
            if (!server.goal()) {
              const crew = namedCrew(directory, server.session, language);
              await server.start({
                crew,
                goal: goalRecord(purpose, nextName, false),
                work: server.assignments(purpose),
              });
              team(crew);
              if (nextName !== settings.name) {
                configure((old) => ({ ...old, name: nextName }));
                save("settings", { ...settings, name: nextName });
              }
            }
          }}
        />
      )}
      {server && (
        <HullIntegrityBanner
          enabled={hosted}
          hidden={panel === "hulls" || hullGateOpen}
          onOpen={() => go("hulls")}
        />
      )}
      <Bridge
        connectSubscription={!connected && canLink ? () => go("add") : undefined}
        account={
          server?.session.user && logout ? { name: server.session.user.name, owner, logout } : undefined
        }
        firstOfficer={{ reply: officerReply, action: actions, serial: mission.serial }}
        loadConversation={canLink && server?.session.user && inbox ? loadConversation : undefined}
        agentReply={(uid, body, log) => {
          const gate = chatGate(directory, uid, { paused, canLink });
          if (!gate.ok) return Promise.reject(Error(t[gate.reason]));
          const history = historyFromLog(log);
          const reqId = stableRequestId("chat", uid, nextTurnKey(), body);
          const toolsPrompt =
            confirmedTitle(purpose, confirmed)
              ? joinPrompts(meetingToolPrompt(directory, language, uid), scheduleToolPrompt(language))
              : "";
          const send = (instructions: string) =>
            deliverDirect({
              id: reqId,
              recipientId: uid,
              entry: body,
              history,
              instructions: joinPrompts(instructions, toolsPrompt),
              senderId: server?.session.user?.id,
              scope: directScope(server?.session.user?.id),
              source: "captain",
            });
          const run = uid === OFFICER_ID && confirmed ? board.discuss(send, t.invalidBoard) : send("");
          if (!confirmedTitle(purpose, confirmed)) return run;
          return run.then((answer) => {
            const parsed = parseChatAction(answer, directory, uid, body, reqId);
            const answer2 = chatAnswer(parsed, t);
            if (answer2.consent) {
              setConsentError("");
              setPendingConsent(answer2.consent);
            }
            return answer2.text;
          });
        }}
        yard={yard}
        name={settings.name}
        channel={server?.session.user?.id}
        portrait=""
        crew={people}
        life={life.snapshot}
        onCrewHold={owner && server ? life.hold : undefined}
        paused={clock.paused}
        setPaused={clock.request}
        elapsedSeconds={clock.seconds}
        canPause={owner && clock.ready}
        meetingIds={meetingIds}
        patrol={patrol}
        onMeeting={canLink ? (ids) => openMeeting(ids) : undefined}
        onProfile={(id) => {
          closeMeeting();
          openProfile(id);
          setPanels(["crew"]);
        }}
        onTerminal={(id) => {
          closeMeeting();
          openTerminal(id);
          setTerminalFrom("chat");
          go("terminal");
        }}
        contacts={bridgeContacts}
        deckContacts={contacts}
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
        contextPage={
          showOverview || (confirmed && !!server)
            ? {
                label,
                icon: <BoardIcon />,
                active: panel === "dashboard",
                open: () => {
                  closeMeeting();
                  yard.toggle(false);
                  setPanels(["dashboard"]);
                },
              }
            : undefined
        }
        activePage={
          yard.open
            ? "yard"
            : panel === "add"
              ? "crew"
              : panel === "phone"
                ? "tasks"
                : panel && ["crew", "dashboard", "tasks", "vault", "skills", "research", "signals", "pathfinding", "hulls", "ark", "awakening", "terminal", "invite"].includes(panel)
                  ? panel
                  : undefined
        }
        navigate={(page) => {
          closeMeeting();
          openProfile(undefined);
          setPhoneDraft(undefined);
          yard.toggle(false);
          if (page === "start") {
            beginConversation();
            return;
          }
          setPanels([page]);
        }}
        leave={close}
        intent={intent}
        motion={settings.motion}
        workingIds={workingIds}
        duty={!connected ? "offline" : "work"}
        notice={connected ? "" : t.offline}
        summary={() => (
          <Goals
            goal={project}
            board={activeBoard}
            paused={paused}
            onDiscuss={owner ? discuss : undefined}
          />
        )}
        radio={() => <Sound paused={paused} />}
        reply={(value) => {
          if (paused) return Promise.reject(Error(t.paused));
          if (!owner) return Promise.reject(Error(t.noAccess));
          if (!mira || !subscription || !canLink) return Promise.reject(Error(t.offline));
          return deliverDirect({
            id: stableRequestId("direct", mira.id, nextTurnKey(), value),
            recipientId: mira.id,
            entry: value,
            history: [],
            senderId: server?.session.user?.id,
            scope: directScope(server?.session.user?.id),
            source: "captain",
          });
        }}
      />
      {clock.dialog}
      {meeting && !panel && (
        <aside className={styles.meetingOverlay} aria-label={t.meeting}>
          <CutFrame as="div" className={styles.meetingFrame}>
            <TeamLog
              directory={directory}
              task={meeting.task}
              goal={confirmedTitle(purpose, confirmed)}
              paused={paused}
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
          </CutFrame>
        </aside>
      )}
      {exclusion.dialog}
      {pendingConsent && (
        <ConsentDialog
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
          onConfirm={() => void confirmConsent()}
        />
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
            canRun={canLink && !execution.running}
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
      {panel === "terminal" && (
        <Terminal
          channel={liveTerminal}
          memberId={terminalId}
          directory={directory}
          tasks={items}
          paused={paused}
          returnTo={terminalFrom}
          onBack={() => (terminalFrom === "profile" ? back() : talk({ view: "talk", id: terminalId }))}
          onConnect={() => setPanels(["crew"])}
        />
      )}
      {shownPanel && !showGuide && (
        <Window
          key={shownPanel}
          title={shownPanel === "dashboard" ? label : t[shownPanel]}
          onClose={close}
          back={
            panels.length > 1
              ? () => {
                  setPending(undefined);
                  if (shownPanel === "phone") setPhoneDraft(undefined);
                  back();
                }
              : undefined
          }
          size={
            shownPanel === "phone"
              ? "medium"
              : ["vault", "skills", "research", "signals", "pathfinding", "hulls", "ark", "awakening", "invite", "canon", "tasks", "crew", "dashboard", "add", "terminal"].includes(shownPanel)
                ? "large"
                : "note"
          }
        >
          {shownPanel === "provider" && provider}
          {shownPanel === "phone" && canLink && phoneDraft && (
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
              hosted={canLink}
              participant={!owner}
              about={shownPanel === "about"}
              value={settings}
              onSave={(next) => {
                const stored = save("settings", next);
                configure(next);
                // The ship name of a hosted project lives on the server; the star motion in this browser.
                return server && owner ? saveGoal(purpose, next.name) : stored;
              }}
              onInfo={() => go("about")}
              onIntro={owner ? () => go("start") : undefined}
            />
          )}
          {shownPanel === "tasks" && (
            <Assignments
              directory={directory}
              items={items}
              goal={confirmedTitle(purpose, confirmed)}
              subgoals={purpose.subgoals}
              onTalk={(id) => talk({ view: "talk", id })}
              onMeeting={canLink ? openTaskMeeting : undefined}
              onSendToPhone={canLink ? openTaskPhone : undefined}
              onGoal={
                owner
                  ? (selected?: Subgoal) => beginConversation(purpose.title || undefined, selected)
                  : undefined
              }
              guided={false}
              paused={paused}
              onChange={editItems}
              runningTask={execution.running}
              onRun={canLink ? execution.run : undefined}
            />
          )}
          {(shownPanel === "crew" || shownPanel === "add") && (
            <>
              {projectSkillsError && owner && <Notice>{t.skillsLoadFailed}</Notice>}
              <Crew
              key={profileId ?? shownPanel}
              initialMemberId={profileId}
              directory={rosterDirectory}
              profiles={contacts}
              onTalk={(id) => talk({ view: "talk", id })}
              onMeeting={canLink ? (ids) => openMeeting(ids) : undefined}
              memberTools={canLink ? renderMemberTools : undefined}
              memberLife={server ? renderMemberLife : undefined}
              extraDepartments={departmentNames}
              departmentsPanel={
                server ? (
                  <Departments
                    directory={rosterDirectory}
                    owner={canLink}
                    paused={paused}
                    onDepartmentsChange={setDepartmentNames}
                    onMoveMemberDepartment={
                      canLink && !paused
                        ? (memberId, dept) => {
                            const next = moveMember(directory, memberId, "department", dept);
                            if (next !== directory) updateTeam(next);
                          }
                        : undefined
                    }
                  />
                ) : undefined
              }
              lifePanel={
                server ? (
                  <Life
                    id={LIFE_ID}
                    endpoint={LIFE_ENDPOINT}
                    life={life.snapshot}
                    directory={directory}
                    owner={owner}
                    paused={paused}
                    onChange={life.accept}
                  />
                ) : undefined
              }
              startAdding={shownPanel === "add"}
              paused={paused}
              onChange={owner ? updateTeam : undefined}
              onInvite={owner ? () => go("invite") : undefined}
              phonePanel={canLink ? <Phones paused={paused} /> : undefined}
              loadModels={canLink ? loadModels : undefined}
              machinePanel={
                canLink ? (
                  <Machines
                    local={localMachine(directory)}
                    publication={publicLink}
                    onChange={install}
                  />
                ) : undefined
              }
              canLink={canLink}
              onLive={canLink ? live : undefined}
              onTerminal={(id) => {
                openTerminal(id);
                setTerminalFrom("profile");
                go("terminal");
              }}
              onExclude={owner && server ? exclusion.request : undefined}
            />
            </>
          )}
          {shownPanel === "vault" && (
            <Vault
              hosted={hosted}
              accountId={server?.session.user?.id}
              paused={paused}
            />
          )}
          {shownPanel === "skills" && (
            <>
              {projectSkillsError && <Notice>{t.skillsLoadFailed}</Notice>}
              <Skills
                directory={directory}
                paused={paused}
                owner={owner}
                onMutate={bumpSkills}
              />
            </>
          )}
          {shownPanel === "research" && (
            <Research
              directory={directory}
              paused={paused}
              owner={owner}
            />
          )}
          {shownPanel === "signals" && (
            <Signals
              directory={directory}
              paused={paused}
              owner={owner}
            />
          )}
          {shownPanel === "pathfinding" && (
            <Pathfinding
              directory={directory}
              paused={paused}
              owner={owner}
            />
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
                <ProjectTools snapshot={sandboxSnapshot} owner={canLink} paused={paused} />
              )}
            </div>
          )}
        </Window>
      )}
    </>
  );
}
