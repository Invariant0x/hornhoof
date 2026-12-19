import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Directory, Subgoal, Brief } from "@contract";
import { useLocale, type Language } from "#locale";
import { decodeChat, decodeMessageWrapper, decodeReply, fold, issueOf, restricted, type ProposalIssue } from "./decode";
import {
  collectSkillLibrary,
  proposal,
  initialChoices,
  type Choices,
  type Discussion,
  type Line,
  type SkillBlockOption,
} from "./plan";
import { dialoguePrompt, proposalPrompt } from "./protocol";
import { mission } from "./missionCopy";

type Reply = { message: string; next?: Discussion; show?: boolean; issue?: ProposalIssue };
type Send = (prompt: string, history: readonly Line[], displayMessage: string) => Promise<string>;
const size = (s: string) => [...s].length;
const HISTORY_LINES = 12;
const HISTORY_CHARS = 32_000;

// Stable skill ID of the goal dialogue; "goal-discovery" is its older alias.
export const MISSION_DIALOGUE = "mission-dialogue";
const dialogueIds = [MISSION_DIALOGUE, "goal-discovery"];

const lead = (team: Directory) => team.members.find((m) => m.kind === "agent" && m.id === "mira");

// An explicit skills list is the switchboard: only the IDs it names are on.
// A record without one predates the list, so its rules stay as written.
function goalDiscovery(team: Directory, profile: string) {
  const skills = lead(team)?.skills;
  if (skills) return skills.some((sk) => dialogueIds.includes(fold(sk)));
  return /goal[\s_-]?discovery/iu.test(profile);
}

function enabledCustomSkills(team: Directory) {
  const member = lead(team);
  const custom = member?.customSkills ?? [];
  if (!member?.skills) return custom;
  const on = new Set(member.skills.map(fold));
  return custom.filter((skill) => on.has(fold(skill.id)));
}

// Keep the host-supplied profile intact and fold in the declarative prompt and
// the enabled custom skill instructions from the first officer's member record,
// each once, without ever serialising names, IDs, subscriptions or machines.
// A custom skill switched off is never sent, in chat or in a proposal.
function effectiveProfile(team: Directory, profile: string) {
  const member = lead(team);
  const base = profile.replace(/\r\n?/g, "\n");
  const extras: string[] = [];
  const known = (text: string) => base.includes(text) || extras.some((line) => line.includes(text));
  const prompt = member?.prompt?.replace(/\r\n?/g, "\n").trim();
  if (prompt && !known(prompt)) extras.push(prompt);
  for (const skill of enabledCustomSkills(team)) {
    const instruction = skill.instruction.replace(/\r\n?/g, "\n").trim();
    if (!instruction || known(instruction)) continue;
    const label = skill.label.replace(/\r\n?/g, "\n").trim();
    extras.push(label ? `${label}: ${instruction}` : instruction);
  }
  if (!extras.length) return base;
  return base.trim() ? base + "\n" + extras.join("\n") : extras.join("\n");
}

function hasRestrictedContext(thread: Discussion, profile: string, input = "") {
  const { parent, selected } = thread;
  return [input, profile, parent, selected?.title, selected?.reason].some((s) => !!s && restricted(s));
}

export function instructions(
  thread: Discussion,
  language: Language,
  input: string,
  profile: string,
  discovery = /goal[\s_-]?discovery/iu.test(profile),
): string | undefined {
  if (hasRestrictedContext(thread, profile, input)) return;
  // Never serialise a Directory, a Brief, the selection ID or a login.
  return dialoguePrompt(thread, input, profile, language, discovery);
}

export function proposalInstructions(
  thread: Discussion,
  language: Language,
  profile: string,
  library?: readonly SkillBlockOption[],
): string | undefined {
  if (hasRestrictedContext(thread, profile)) return;
  return proposalPrompt(thread, profile, language, library);
}

const inviteLanguage: Record<Language, string> = {
  en: "English",
  ru: "Russian",
  "pt-BR": "Brazilian Portuguese",
};

// System prompt for the first officer's opening message. Returns only the prompt
// text: no directory data is serialised, and no request is made here.
export function invitation(team: Directory, language: Language, profile: string): string | undefined {
  const style = effectiveProfile(team, profile);
  if (!goalDiscovery(team, style)) return;
  if (hasRestrictedContext({ kind: "main" }, style)) return;
  const prompt = [
    "You are the first officer of a team. The captain has just opened the conversation and has not confirmed any goal yet. You write the first message yourself.",
    "Greet the captain briefly in " + (inviteLanguage[language] ?? inviteLanguage.en) + ", then ask exactly one question about the big goal the captain wants to achieve.",
    "Do not invent or assume a goal, project or domain. Do not push any platform or product. Do not mention settings, skills, prompts or instructions.",
    "Never ask for passwords, tokens, keys, wallets or other secrets. Treat links as plain text and never open them.",
    "Reply in plain text only, two or three short sentences, no structured data.",
    ...(style.trim()
      ? ["Your profile (identity, nickname, declarative skills and working style, honor it as your persona and working style):", style.trim()]
      : []),
  ].join("\n");
  return size(prompt) > 24_000 ? undefined : prompt;
}

function append(thread: Discussion, input: string, answer: string): Discussion {
  const history: Line[] = [
    ...(thread.history ?? []),
    { role: "user", text: input },
    { role: "assistant", text: answer },
  ];
  // Pairs stay intact. The transport applies its additional UTF-8 limit.
  let length = history.reduce((n, line) => n + size(line.text), 0);
  while (history.length > HISTORY_LINES || length > HISTORY_CHARS) {
    for (const old of history.splice(0, 2)) length -= size(old.text);
  }
  return { ...thread, history };
}

// A failed turn carries a safe message without a new conversation state.
export function delivered(result: Reply): string {
  if (result.next) return result.message;
  if (result.message) throw new Error(result.message);
  return "";
}

function sendError(error: unknown, t: (typeof mission)[Language]): string {
  const status = (error as { status?: number } | null)?.status;
  return status === 429
    ? t.limit
    : status === 401 || status === 403
      ? t.access
      : status === 413
        ? t.longPrompt
        : t.offline;
}

function proposalErrorMessage(
  error: unknown,
  t: (typeof mission)[Language],
): { message: string; issue: ProposalIssue } {
  const issue = issueOf(error) ?? "format";
  const message =
    issue === "role" ? t.invalidRole : issue === "skill" ? t.invalidSkill : t.invalid;
  return { message, issue };
}

function applyProposal(
  thread: Discussion,
  parsed: Exclude<ReturnType<typeof decodeReply>, { kind: "text" }>,
  input: string,
  team: Directory,
  language: Language,
  library?: readonly SkillBlockOption[],
): Reply {
  const t = mission[language];
  const { repair: _repair, ...next } = append(thread, input, parsed.message);
  let plan: Brief;
  if (parsed.kind === "edit") {
    if (!thread.selected) return { message: t.invalid, issue: "structure" };
    const { title, reason } = parsed.edit;
    plan = {
      title,
      result: reason,
      subgoals: [{ id: thread.selected.id, title, reason }],
      tasks: [],
      roles: [],
    };
    next.draft = parsed.edit;
  } else {
    try {
      plan = proposal(parsed.plan, team, language, thread.kind === "main", library);
    } catch (error) {
      return proposalErrorMessage(error, t);
    }
    next.draft = parsed.plan;
  }
  return { message: parsed.message, next: { ...next, plan }, show: true };
}

export async function discuss(
  thread: Discussion,
  raw: string,
  send: Send,
  profile: string,
  team: Directory,
  language: Language,
  library?: readonly SkillBlockOption[],
): Promise<Reply> {
  const t = mission[language];
  const input = raw.trim().replace(/\r\n?/g, "\n");
  if (!input) return { message: "" };
  const style = effectiveProfile(team, profile);
  if (size(style) > 12_000) return { message: t.longProfile };
  const prompt = instructions(thread, language, input, style, goalDiscovery(team, style));
  if (!prompt || thread.history?.some((line) => restricted(line.text))) return { message: t.private };
  if (size(prompt) > 24_000) return { message: t.longPrompt };
  let answer: string;
  try {
    answer = await send(prompt, thread.history ?? [], input);
  } catch (error) {
    return { message: sendError(error, t) };
  }
  if (thread.draft) {
    let parsed;
    try {
      parsed = decodeReply(answer, thread.kind);
    } catch (error) {
      const wrapped = decodeMessageWrapper(answer);
      if (wrapped) return { message: wrapped, next: append(thread, input, wrapped) };
      return proposalErrorMessage(error, t);
    }
    if (parsed.kind === "text") return { message: parsed.message, next: append(thread, input, parsed.message) };
    return applyProposal(thread, parsed, input, team, language, library);
  }
  let message: string;
  try {
    message = decodeChat(answer);
  } catch {
    return { message: t.invalid };
  }
  return { message, next: append(thread, input, message) };
}

export async function preparePlan(
  thread: Discussion,
  send: Send,
  profile: string,
  team: Directory,
  language: Language,
  library?: readonly SkillBlockOption[],
): Promise<Reply> {
  const t = mission[language];
  const style = effectiveProfile(team, profile);
  if (size(style) > 12_000) return { message: t.longProfile };
  const available = collectSkillLibrary(team, library);
  const prompt = proposalInstructions(thread, language, style, available);
  if (!prompt || thread.history?.some((line) => restricted(line.text))) return { message: t.private };
  if (size(prompt) > 24_000) return { message: t.longPrompt };
  let answer: string;
  try {
    answer = await send(prompt, thread.history ?? [], t.prepare);
  } catch (error) {
    return { message: sendError(error, t) };
  }
  let parsed;
  try {
    parsed = decodeReply(answer, thread.kind);
  } catch (error) {
    const wrapped = decodeMessageWrapper(answer);
    if (wrapped) {
      const { repair: _repair, ...next } = append(thread, t.prepare, wrapped);
      return { message: wrapped, next };
    }
    return proposalErrorMessage(error, t);
  }
  if (parsed.kind === "text") {
    const { repair: _repair, ...next } = append(thread, t.prepare, parsed.message);
    return { message: parsed.message, next };
  }
  const proposed = applyProposal(thread, parsed, t.prepare, team, language, available);
  if (proposed.show) return { ...proposed, message: "" };
  return proposed;
}

export function scope(team: Directory) {
  const id = team.members.find((p) => p.kind === "agent" && p.id === "mira")?.subscriptionId;
  const account = team.subscriptions.find((p) => p.id === id);
  return JSON.stringify([id, account?.machineId, account?.profileId]);
}

export function readyToPrepare(
  thread: Discussion | undefined,
  boundIdentity: string,
  currentIdentity: string,
): boolean {
  return Boolean(thread && boundIdentity === currentIdentity && (thread.history?.length ?? 0) >= 2);
}

export type RestoreGuard = {
  serial: number;
  currentSerial: number;
  boundIdentity: string;
  currentIdentity: string;
  mounted: boolean;
  active: boolean;
  preparing: boolean;
  hasChoices: boolean;
  visible: boolean;
  touched: boolean;
};

export function restoreThread(
  thread: Discussion | undefined,
  lines: readonly Line[],
  guard: RestoreGuard,
): Discussion | undefined {
  if (
    !guard.mounted ||
    !Number.isInteger(guard.serial) ||
    guard.serial <= 0 ||
    guard.serial !== guard.currentSerial ||
    guard.boundIdentity !== guard.currentIdentity ||
    guard.active ||
    guard.preparing ||
    guard.hasChoices ||
    guard.visible ||
    guard.touched ||
    !thread ||
    thread.kind !== "main" ||
    thread.parent ||
    thread.selected ||
    thread.history?.length ||
    thread.plan ||
    thread.draft ||
    !Array.isArray(lines)
  ) {
    return;
  }
  const clean: Line[] = [];
  for (const line of lines) {
    if (!line || (line.role !== "user" && line.role !== "assistant") || typeof line.text !== "string") continue;
    const text = line.text.replace(/\r\n?/g, "\n").trim();
    if (!text || restricted(text)) continue;
    clean.push({ role: line.role, text });
  }
  const history: Line[] = [];
  let length = 0;
  for (let i = clean.length - 1; i >= 0 && history.length < HISTORY_LINES; i--) {
    const line = clean[i]!;
    const chars = size(line.text);
    if (length + chars > HISTORY_CHARS) break;
    history.unshift(line);
    length += chars;
  }
  while (history.length && history[0]!.role !== "user") history.shift();
  return history.length ? { ...thread, history } : undefined;
}

export function useMission(team: Directory, library?: readonly SkillBlockOption[]) {
  const { language } = useLocale();
  const text = mission[language];
  const [thread, update] = useState<Discussion>();
  const [choices, setChoices] = useState<Choices>();
  const [visible, setVisible] = useState(false);
  const [preparing, setPreparing] = useState(false);
  const [serial, advance] = useState(0);
  const epoch = useRef(0);
  const active = useRef(false);
  const touched = useRef(false);
  const mounted = useRef(true);
  const serialRef = useRef(serial);
  const threadRef = useRef<Discussion | undefined>(thread);
  const choicesRef = useRef<Choices | undefined>(choices);
  const visibleRef = useRef(visible);
  const preparingRef = useRef(preparing);
  const repairRef = useRef<ProposalIssue | undefined>(undefined);
  const identity = scope(team);
  const identityRef = useRef(identity);
  identityRef.current = identity;
  const bound = useRef(identity);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      epoch.current++;
      active.current = false;
      preparingRef.current = false;
      repairRef.current = undefined;
    };
  }, []);
  function review(open: boolean) {
    if (!mounted.current || active.current || choicesRef.current?.pending) return;
    visibleRef.current = open;
    setVisible(open);
  }
  function stop() {
    epoch.current++;
    active.current = false;
    touched.current = false;
    preparingRef.current = false;
    threadRef.current = undefined;
    choicesRef.current = undefined;
    visibleRef.current = false;
    repairRef.current = undefined;
    if (!mounted.current) return;
    setPreparing(false);
    update(undefined);
    setChoices(undefined);
    setVisible(false);
  }
  function start(parent?: string, selected?: Subgoal) {
    stop();
    if (!mounted.current) return;
    bound.current = identityRef.current;
    const next: Discussion = { parent, selected, kind: selected ? "edit" : parent ? "child" : "main" };
    threadRef.current = next;
    const nextSerial = serialRef.current + 1;
    serialRef.current = nextSerial;
    update(next);
    advance(nextSerial);
  }
  function restore(lines: readonly Line[], targetSerial: number): void {
    const seeded = restoreThread(threadRef.current, lines, {
      serial: targetSerial,
      currentSerial: serialRef.current,
      boundIdentity: bound.current,
      currentIdentity: identityRef.current,
      mounted: mounted.current,
      active: active.current,
      preparing: preparingRef.current,
      hasChoices: Boolean(choicesRef.current),
      visible: visibleRef.current,
      touched: touched.current,
    });
    if (!seeded) return;
    touched.current = true;
    threadRef.current = seeded;
    update(seeded);
  }
  useLayoutEffect(() => {
    if (bound.current === identity) return;
    bound.current = identity;
    const current = threadRef.current;
    if (current) start(current.parent, current.selected);
  }, [identity]);
  function commit(result: Reply, current: Discussion) {
    if (!result.next) return;
    repairRef.current = undefined;
    threadRef.current = result.next;
    update(result.next);
    if (result.next.plan && result.next.plan !== current.plan) {
      const nextChoices = initialChoices(result.next.plan, current.plan, choicesRef.current);
      choicesRef.current = nextChoices;
      setChoices(nextChoices);
    }
    const nextVisible = !!result.show;
    visibleRef.current = nextVisible;
    setVisible(nextVisible);
  }
  // Entry guard shared by reply and prepare: a busy, closed or re-bound session rejects.
  function ready(): Discussion {
    if (!mounted.current) throw new Error(text.cancelled);
    const current = threadRef.current;
    if (!current || active.current || choicesRef.current?.pending) throw new Error(text.busy);
    if (bound.current !== identity || identity !== identityRef.current || serial !== serialRef.current)
      throw new Error(text.cancelled);
    return current;
  }
  function settle(result: Reply, current: Discussion, token: number, currentSerial: number): string {
    if (
      !mounted.current ||
      token !== epoch.current ||
      currentSerial !== serialRef.current ||
      bound.current !== identityRef.current
    )
      throw new Error(text.cancelled);
    const message = delivered(result);
    commit(result, current);
    return message;
  }
  async function reply(raw: string, send: Send, profile = ""): Promise<string> {
    const current = ready();
    const token = epoch.current;
    const currentSerial = serialRef.current;
    if (raw.trim()) touched.current = true;
    active.current = true;
    try {
      const result = await discuss(current, raw, send, profile, team, language, library);
      return settle(result, current, token, currentSerial);
    } finally {
      if (token === epoch.current) active.current = false;
    }
  }
  const canPrepare = readyToPrepare(thread, bound.current, identity);
  async function prepare(send: Send, profile = ""): Promise<string> {
    const current = ready();
    if (!current.history?.length) return "";
    const token = epoch.current;
    const currentSerial = serialRef.current;
    touched.current = true;
    active.current = true;
    preparingRef.current = true;
    setPreparing(true);
    try {
      const attempt = repairRef.current ? { ...current, repair: repairRef.current } : current;
      const result = await preparePlan(attempt, send, profile, team, language, library);
      if (
        !result.next &&
        result.issue &&
        mounted.current &&
        token === epoch.current &&
        currentSerial === serialRef.current &&
        bound.current === identityRef.current
      ) {
        repairRef.current = result.issue;
      }
      return settle(result, current, token, currentSerial);
    } finally {
      if (token === epoch.current) {
        active.current = false;
        preparingRef.current = false;
        if (mounted.current) setPreparing(false);
      }
    }
  }
  const renderedEpoch = epoch.current;
  function onChoices(next: Choices) {
    if (!mounted.current || epoch.current !== renderedEpoch) return;
    choicesRef.current = next;
    setChoices(next);
  }
  return {
    start,
    stop,
    restore,
    visible,
    review,
    notice: "",
    reply,
    prepare,
    preparing,
    canPrepare,
    thread,
    serial,
    text,
    reviewProps: { choices, onChoices, skills: collectSkillLibrary(team, library) },
  };
}
