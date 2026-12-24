import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Directory } from "@contract";
import { useLocale, type Language } from "#locale";
import { officerOf } from "../../../crew/ui/web";
import { decodeChat } from "./decode";
import { dialoguePrompt, GOAL_CONTINUATION_RULE, openingPrompt, type Discussion, type Line } from "./protocol";
import { mission } from "./missionCopy";

type Reply = { message: string; next?: Discussion };
/** A letter the captain already sent that waits in the inbox without its sender, with the id it was accepted under. */
type Waiting = { requestId: string; text: string };
type HandOver = (letter: Waiting, prompt: string, history: readonly Line[], displayMessage: string) => Promise<string>;
type Send = (prompt: string, history: readonly Line[], displayMessage: string) => Promise<string>;
const size = (s: string) => [...s].length;
const HISTORY_LINES = 12;
const HISTORY_CHARS = 32_000;
const fold = (s: string) => s.trim().toLocaleLowerCase();

// Stable skill ID of the goal dialogue; "goal-discovery" is its older alias.
export const MISSION_DIALOGUE = "mission-dialogue";
const dialogueIds = [MISSION_DIALOGUE, "goal-discovery"];

// An explicit skills list is the switchboard: only the IDs it names are on.
// A record without one predates the list, so its rules stay as written.
function goalDiscovery(team: Directory, profile: string) {
  const skills = officerOf(team)?.skills;
  if (skills) return skills.some((sk) => dialogueIds.includes(fold(sk)));
  return /goal[\s_-]?discovery/iu.test(profile);
}

/** Infinite-flight continuation rule, active only when the goal-setting skill is enabled on the first officer. */
export function goalContinuationRule(team: Directory): string {
  return goalDiscovery(team, "") ? GOAL_CONTINUATION_RULE : "";
}

function enabledCustomSkills(team: Directory) {
  const member = officerOf(team);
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
  const member = officerOf(team);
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

/**
 * One ordinary turn for each waiting letter, all asked before any is answered: `send` is called for every letter in
 * this same pass, so each has its sender before the inbox reaches it. A later letter's history holds the earlier ones.
 */
export function handOverTurns(
  thread: Discussion,
  letters: readonly Waiting[],
  send: HandOver,
  profile: string,
  team: Directory,
  language: Language,
): Array<Promise<Reply>> {
  let seen = thread;
  return letters.map((letter) => {
    const turn = discuss(seen, letter.text, (prompt, history, visible) => send(letter, prompt, history, visible), profile, team, language);
    seen = { ...seen, history: [...(seen.history ?? []), { role: "user", text: letter.text }] };
    return turn;
  });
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

/** F08 MEDIA: the file lines a letter carries go after the text as its trailing block, as inbox and providers read them. */
function withFiles(text: string, files: readonly string[]): string {
  return files.length ? `${text}\n\n${files.join("\n")}` : text;
}

/**
 * One turn of the conversation. `files` are the letter's file lines, ready made (`[[hh-file:…]]`): they go with the
 * prompt and the visible text as a trailing block, never into the goal conversation or its records.
 */
export async function discuss(
  thread: Discussion,
  raw: string,
  send: Send,
  profile: string,
  team: Directory,
  language: Language,
  files: readonly string[] = [],
): Promise<Reply> {
  const t = mission[language];
  const input = raw.trim().replace(/\r\n?/g, "\n");
  if (!input && !files.length) return { message: "" };
  const style = effectiveProfile(team, profile);
  const prompt = dialoguePrompt(input, style, language, goalDiscovery(team, style));
  if (size(prompt) > 1 << 20) return { message: t.longPrompt };
  let answer: string;
  try {
    answer = await send(withFiles(prompt, files), thread.history ?? [], withFiles(input, files));
  } catch (error) {
    return { message: sendError(error, t) };
  }
  // A plan is not read here: the server cuts it off the words.
  let message: string;
  try {
    message = decodeChat(answer);
  } catch {
    return { message: t.invalid };
  }
  return { message, next: append(thread, input, message) };
}

/**
 * The officer's own first turn, asked of the selected model when the conversation is empty and the captain has not
 * written. The model's line is saved by the inbox like any other reply and is the first line of this thread's history,
 * so the captain's first answer is sent with it and the model is never told that nothing was said. `send` gets only the
 * prompt, no history and a routing label as the visible text; the label is not a line of the captain's.
 */
export async function openConversation(
  thread: Discussion,
  send: Send,
  profile: string,
  team: Directory,
  language: Language,
): Promise<Reply> {
  const t = mission[language];
  if (thread.history?.length) return { message: "" };
  const style = effectiveProfile(team, profile);
  const prompt = openingPrompt(style, language, goalDiscovery(team, style));
  if (size(prompt) > 1 << 20) return { message: t.longPrompt };
  let answer: string;
  try {
    answer = await send(prompt, [], t.opening);
  } catch (error) {
    return { message: sendError(error, t) };
  }
  try {
    const message = decodeChat(answer);
    return { message, next: { ...thread, history: [{ role: "assistant", text: message }] } };
  } catch {
    return { message: t.invalid };
  }
}

export function scope(team: Directory) {
  const officer = officerOf(team);
  const id = officer?.subscriptionId;
  const account = team.subscriptions.find((p) => p.id === id);
  return JSON.stringify([id, account?.machineId, account?.profileId, officer?.memoryResetAt]);
}

export type RestoreGuard = {
  serial: number;
  currentSerial: number;
  boundIdentity: string;
  currentIdentity: string;
  mounted: boolean;
  active: boolean;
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
    guard.touched ||
    !thread ||
    thread.history?.length ||
    !Array.isArray(lines)
  ) {
    return;
  }
  const clean: Line[] = [];
  for (const line of lines) {
    if (!line || (line.role !== "user" && line.role !== "assistant") || typeof line.text !== "string") continue;
    const text = line.text.replace(/\r\n?/g, "\n").trim();
    if (!text) continue;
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
  // A conversation the model opened starts with its own line; nothing before the first line is cut.
  return history.length ? { ...thread, history } : undefined;
}

export function useMission(team: Directory) {
  const { language } = useLocale();
  const text = mission[language];
  const [thread, update] = useState<Discussion>();
  const [serial, advance] = useState(0);
  const epoch = useRef(0);
  const active = useRef(false);
  const touched = useRef(false);
  const mounted = useRef(true);
  const serialRef = useRef(serial);
  const threadRef = useRef<Discussion | undefined>(thread);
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
    };
  }, []);
  function stop() {
    epoch.current++;
    active.current = false;
    touched.current = false;
    threadRef.current = undefined;
    if (mounted.current) update(undefined);
  }
  function start() {
    stop();
    if (!mounted.current) return;
    bound.current = identityRef.current;
    const next: Discussion = { kind: "main" };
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
    if (threadRef.current) start();
  }, [identity]);
  function commit(result: Reply) {
    if (!result.next) return;
    threadRef.current = result.next;
    update(result.next);
  }
  // Entry guard shared by reply and prepare: a busy, closed or re-bound session rejects.
  function ready(): Discussion {
    if (!mounted.current) throw new Error(text.cancelled);
    const current = threadRef.current;
    if (!current || active.current) throw new Error(text.busy);
    if (bound.current !== identity || identity !== identityRef.current || serial !== serialRef.current)
      throw new Error(text.cancelled);
    return current;
  }
  function settle(result: Reply, token: number, currentSerial: number): string {
    if (
      !mounted.current ||
      token !== epoch.current ||
      currentSerial !== serialRef.current ||
      bound.current !== identityRef.current
    )
      throw new Error(text.cancelled);
    const message = delivered(result);
    commit(result);
    return message;
  }
  async function reply(raw: string, send: Send, profile = "", files: readonly string[] = []): Promise<string> {
    const current = ready();
    const token = epoch.current;
    const currentSerial = serialRef.current;
    if (raw.trim()) touched.current = true;
    active.current = true;
    try {
      const result = await discuss(current, raw, send, profile, team, language, files);
      return settle(result, token, currentSerial);
    } finally {
      if (token === epoch.current) active.current = false;
    }
  }
  // Letters that wait without a sender are handed over again; their answers join the thread in the order they were said.
  async function handOver(letters: readonly Waiting[], send: HandOver, profile = "", said: readonly Line[] = []): Promise<void> {
    if (!letters.length) return;
    // After the goal is approved no thread is open: the letters are asked from the saved lines and join no thread.
    if (!threadRef.current) {
      const results = await Promise.all(handOverTurns({ kind: "main", history: [...said] }, letters, send, profile, team, language));
      const failed = results.find((result) => !result.next && result.message);
      if (failed) throw new Error(failed.message);
      return;
    }
    const current = ready();
    const token = epoch.current;
    const currentSerial = serialRef.current;
    active.current = true;
    try {
      const results = await Promise.all(handOverTurns(current, letters, send, profile, team, language));
      // A single letter is settled as any reply; several are added as said lines.
      if (results.length === 1) return void settle(results[0]!, token, currentSerial);
      const answered = results.flatMap((result, i) => (result.next ? [{ input: letters[i]!.text, answer: result.message }] : []));
      const joined = answered.reduce((thread, turn) => append(thread, turn.input, turn.answer), current);
      settle({ message: "", next: joined }, token, currentSerial);
      const failed = results.find((result) => !result.next && result.message);
      if (failed) throw new Error(failed.message);
    } finally {
      if (token === epoch.current) active.current = false;
    }
  }
  // The officer opens the conversation: one turn, only on the empty first thread; it never counts as the captain typing.
  async function open(send: Send, profile = ""): Promise<string> {
    const current = ready();
    if (current.history?.length) return "";
    const token = epoch.current;
    const currentSerial = serialRef.current;
    active.current = true;
    try {
      const result = await openConversation(current, send, profile, team, language);
      return settle(result, token, currentSerial);
    } finally {
      if (token === epoch.current) active.current = false;
    }
  }
  return { start, stop, restore, reply, handOver, open, thread, serial, text };
}
