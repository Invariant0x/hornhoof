import { useEffect, useRef } from "react";
import { cleanText, standing } from "#api";
import { useCopy } from "#locale";
import type { Directory, Member, Connection, WorkItem } from "@contract";
import { chatTaskContext } from "./executionContext";

type Msg = { role: "user" | "assistant"; text: string };
/** The part of a purpose that a chat turn reads (the goals slice's `Purpose` has these fields). */
type ExecPurpose = { title: string; result?: string; tasks: WorkItem[] };
type ExecServer = { owner: boolean };

/** What a chat turn needs from other slices and from the host's wording; the host supplies it. */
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
    requestId?: string,
  ) => Promise<string>;
  activeAccount: (directory: Directory, member?: Member) => Connection | undefined;
  agentContext: (member: Member) => string;
  /** The first officer (crew `officerOf`). */
  officer: (directory: Directory) => Member | undefined;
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

export function useTaskExecution<P extends ExecPurpose>(context: Context<P>, ports: ExecutionPorts) {
  const t = ports.messages,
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
  async function call(
    account: Connection,
    person: Member,
    message: string,
    history: readonly Msg[] = [],
    displayMessage?: string,
    external?: AbortSignal,
    requestId?: string,
  ) {
    if (live.current.paused) throw Error(t.paused);
    if (external?.aborted) throw new DOMException(t.cancelled, "AbortError");
    if (!live.current.server?.owner || !account.profileId || person.kind !== "agent")
      throw Error(t.unavailable);
    if (Array.from(message).length > 1 << 20) throw Error(n.limit);
    const signal = new AbortController();
    const requestSignal = external ? AbortSignal.any([signal.signal, external]) : signal.signal;
    const route = backend(account.machineId);
    inflight.current.add(signal);
    const visible = cleanText(displayMessage ?? "") || undefined;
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
        requestId,
      );
      const now = live.current.directory;
      // Whether the machine is listed as online is not asked: the reply came.
      const member = now.members.find((m) => m.id === person.id);
      const current = now.subscriptions.find((s) => s.id === member?.subscriptionId);
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw new DOMException(t.cancelled, "AbortError");
      if (
        current?.id !== account.id ||
        current.profileId !== account.profileId ||
        current.machineId !== account.machineId
      )
        throw Error(n.changed);
      return reply;
    } catch (error) {
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw new DOMException(t.cancelled, "AbortError");
      throw error;
    } finally {
      inflight.current.delete(signal);
    }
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
    const message = [
      standing(agentContext(actor)),
      confirmed && purpose.title && "Goal: " + purpose.title,
      confirmed && purpose.result && "Outcome: " + purpose.result,
      ...chatTaskContext(actor, ports.officer(directory)?.id === actor.id, purpose.tasks, ports.skillLibrary),
      instructions,
      entry,
    ]
      .filter(Boolean)
      .join("\n");
    return call(source, actor, message, history, displayMessage, signal, requestId);
  }
  return { ask, call };
}
