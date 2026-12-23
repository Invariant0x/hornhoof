import { useEffect, useRef } from "react";
import { useCopy, useLocale, type Language } from "#locale";
import type { Directory, HandIn, Member, Connection, ReplySchema, WorkItem } from "@contract";
import { chatTaskContext } from "./executionContext";

type Msg = { role: "user" | "assistant"; text: string };
/** F91: a turn's answer with how its work was handed into the task's branch (only the executor's turn on a
 * task in its copy has `handIn`). A host that answers with the text alone hands nothing in. */
export type ChatTurn = { text: string; handIn?: HandIn };
/** The part of a purpose that running a task reads and rewrites (the goals slice's `Purpose` has these fields). */
type ExecPurpose = { title: string; result?: string; tasks: WorkItem[] };
type ExecServer = { localOwner: boolean };

/** What running a task needs from other slices and from the host's wording; the host supplies it. */
export type ExecutionPorts = {
  backend: (machineId?: string) => string;
  chatAt: (
    route: string,
    profileId: string,
    message: string,
    history: readonly Msg[],
    person: Member,
    signal: AbortSignal,
    agentId: string,
    displayMessage?: string,
    responseSchema?: ReplySchema,
    requestId?: string,
    /** F91: named only by a turn on a development task (one with a `repository`); an ordinary task, a chat
     * or a meeting never names it. */
    taskId?: string,
    /** F91: `review` for the reviewer's turn on the task (never a turn in the author's copy); none means work. */
    taskTurn?: "work" | "review",
  ) => Promise<string | ChatTurn>;
  activeAccount: (directory: Directory, member?: Member) => Connection | undefined;
  agentContext: (member: Member, language: Language) => string;
  /** The first officer (crew `officerOf`). */
  officer: (directory: Directory) => Member | undefined;
  skillInstructions: (agentId: string, language: Language, signal?: AbortSignal) => Promise<string>;
  /** Optional bounded project skill library labels (display names only, never internal IDs). */
  skillLibrary?: () => readonly { label: string }[];
  messages: { paused: string; cancelled: string; failed: string; unavailable: string };
};

const notices = {
  en: {
    changed: "The task or its assignment changed. No result was saved.",
    limit: "Shorten the brief or the instructions before running the task.",
  },
  ru: {
    changed: "Задача или назначение изменились. Результат не сохранён.",
    limit: "Сократите описание задачи или инструкции перед запуском.",
  },
  "pt-BR": {
    changed: "A tarefa ou atribuição mudou. O resultado não foi salvo.",
    limit: "Encurte a descrição ou as instruções antes de executar a tarefa.",
  },
};
type Context<P extends ExecPurpose> = {
  server?: ExecServer;
  directory: Directory;
  purpose: P;
  confirmed?: boolean;
  paused: boolean;
};

function cleanDisplayMessage(text?: string): string | undefined {
  if (!text) return undefined;
  let out = "";
  const normalized = text.replace(/\r\n?/g, "\n");
  for (let i = 0; i < normalized.length; i += 1) {
    const code = normalized.charCodeAt(i);
    if ((code < 0x20 && code !== 0x09 && code !== 0x0a) || code === 0x7f) continue;
    out += normalized[i] ?? "";
  }
  const trimmed = out.trim();
  return trimmed || undefined;
}

function makeAbortError(message: string) {
  const err = new Error(message);
  err.name = "AbortError";
  return err;
}

export function useTaskExecution<P extends ExecPurpose>(context: Context<P>, ports: ExecutionPorts) {
  const { language } = useLocale(),
    t = ports.messages,
    n = useCopy(notices);
  const { backend, chatAt, activeAccount, agentContext } = ports;
  const live = useRef(context);
  live.current = context;
  const inflight = useRef(new Set<AbortController>());
  useEffect(() => {
    const active = inflight.current;
    const stop = () => {
      for (const request of active) request.abort();
      active.clear();
    };
    if (context.paused) stop();
    return stop;
  }, [context.paused]);
  async function turn(
    account: Connection,
    person: Member,
    message: string,
    history: readonly Msg[] = [],
    displayMessage?: string,
    external?: AbortSignal,
    responseSchema?: ReplySchema,
    requestId?: string,
    taskId?: string,
    taskTurn?: "work" | "review",
  ) {
    if (live.current.paused) throw Error(t.paused);
    if (external?.aborted) throw makeAbortError(t.cancelled);
    if (!live.current.server?.localOwner || !account.profileId || person.kind !== "agent")
      throw Error(t.unavailable);
    if (Array.from(message).length > 24000) throw Error(n.limit);
    const signal = new AbortController();
    const requestSignal = external ? AbortSignal.any([signal.signal, external]) : signal.signal;
    const route = backend(account.machineId);
    inflight.current.add(signal);
    const visible = cleanDisplayMessage(displayMessage);
    try {
      const reply = await chatAt(
        route,
        account.profileId,
        message,
        history,
        person,
        requestSignal,
        person.id,
        visible,
        responseSchema,
        requestId,
        taskId,
        taskTurn,
      );
      const now = live.current.directory;
      // Whether the machine is listed as online is not asked: the reply came.
      const member = now.members.find((m) => m.id === person.id);
      const current = now.subscriptions.find((s) => s.id === member?.subscriptionId);
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw makeAbortError(t.cancelled);
      if (
        current?.id !== account.id ||
        current.profileId !== account.profileId ||
        current.machineId !== account.machineId
      )
        throw Error(n.changed);
      return typeof reply === "string" ? { text: reply } : reply;
    } catch (error) {
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw makeAbortError(t.cancelled);
      throw error;
    } finally {
      inflight.current.delete(signal);
    }
  }
  /** A turn's text; how its work was handed in matters only to running a task. */
  async function call(...args: Parameters<typeof turn>) {
    return (await turn(...args)).text;
  }
  async function ask(
    id: string,
    entry: string,
    history: readonly Msg[],
    signal?: AbortSignal,
    instructions = "",
    displayMessage = entry,
    requestId?: string,
  ) {
    const { directory, purpose, confirmed = true } = live.current;
    const actor = directory.members.find((m) => m.id === id);
    const source = activeAccount(directory, actor);
    if (!actor || !source) throw Error(t.unavailable);
    const skillBlocks = live.current.server?.localOwner
      ? await ports.skillInstructions(actor.id, language, signal)
      : "";
    const message = [
      agentContext(actor, language),
      skillBlocks,
      confirmed && purpose.title && "Goal: " + purpose.title,
      confirmed && purpose.result && "Outcome: " + purpose.result,
      ...chatTaskContext(actor, ports.officer(directory)?.id === actor.id, purpose.tasks, ports.skillLibrary),
      instructions,
      entry,
    ]
      .filter(Boolean)
      .join("\n");
    return call(source, actor, message, history, displayMessage, signal, undefined, requestId);
  }
  return { ask, call };
}
