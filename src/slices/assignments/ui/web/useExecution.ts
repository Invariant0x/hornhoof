import { useEffect, useRef, useState } from "react";
import { useCopy, useLocale, type Language } from "#locale";
import type { Directory, Member, Connection, ReplySchema, Subgoal, WorkItem } from "@contract";

type Msg = { role: "user" | "assistant"; text: string };
/** The part of a purpose that running a task reads and rewrites (the goals slice's `Purpose` has these fields). */
type ExecPurpose = { title: string; result?: string; tasks: WorkItem[]; subgoals?: Subgoal[] };
/** The project document client, as far as running a task needs it. */
type ExecServer = {
  localOwner: boolean;
  put(key: "workspace/assignments", value: unknown): Promise<boolean>;
  assignments(next: { subgoals?: Subgoal[]; tasks: WorkItem[] }): unknown;
};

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
  ) => Promise<string>;
  activeAccount: (directory: Directory, member?: Member) => Connection | undefined;
  agentContext: (member: Member, language: Language) => string;
  skillInstructions: (agentId: string, language: Language, signal?: AbortSignal) => Promise<string>;
  messages: { paused: string; cancelled: string; failed: string; unavailable: string };
};

const notices = {
  en: {
    changed: "The task or its assignment changed. No result was saved.",
    busy: "An agent is already processing this task.",
    limit: "Shorten the brief or the instructions before running the task.",
  },
  ru: {
    changed: "Задача или назначение изменились. Результат не сохранён.",
    busy: "Агент уже выполняет эту задачу.",
    limit: "Сократите описание задачи или инструкции перед запуском.",
  },
  "pt-BR": {
    changed: "A tarefa ou atribuição mudou. O resultado não foi salvo.",
    busy: "Um agente já está trabalhando nesta tarefa.",
    limit: "Encurte a descrição ou as instruções antes de executar a tarefa.",
  },
};
type Context<P extends ExecPurpose> = {
  server?: ExecServer;
  directory: Directory;
  purpose: P;
  confirmed?: boolean;
  paused: boolean;
  update: (next: P) => void;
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
  const [running, setRunning] = useState<string>();
  const inflight = useRef(new Set<AbortController>());
  const busy = useRef(false);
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
    responseSchema?: ReplySchema,
    requestId?: string,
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
      );
      const now = live.current.directory;
      const current = activeAccount(
        now,
        now.members.find((m) => m.id === person.id),
      );
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw makeAbortError(t.cancelled);
      if (
        current?.id !== account.id ||
        current.profileId !== account.profileId ||
        current.machineId !== account.machineId
      )
        throw Error(n.changed);
      return reply;
    } catch (error) {
      if (live.current.paused) throw Error(t.paused);
      if (external?.aborted || requestSignal.aborted) throw makeAbortError(t.cancelled);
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
    const own = purpose.tasks.find((w) => w.ownerIds.includes(id) && w.status === "active");
    const skillBlocks = live.current.server?.localOwner
      ? await ports.skillInstructions(actor.id, language, signal)
      : "";
    const message = [
      agentContext(actor, language),
      skillBlocks,
      confirmed && purpose.title && "Goal: " + purpose.title,
      confirmed && purpose.result && "Outcome: " + purpose.result,
      own && "Task: " + own.title,
      instructions,
      entry,
    ]
      .filter(Boolean)
      .join("\n");
    return call(source, actor, message, history, displayMessage, signal, undefined, requestId);
  }
  async function execute(taskId: string, agentId: string) {
    const { directory, server, purpose } = live.current;
    const task = purpose.tasks.find((q) => q.id === taskId);
    const actor = directory.members.find((m) => m.id === agentId);
    const account = activeAccount(directory, actor);
    if (
      !server?.localOwner ||
      !task ||
      !task.ownerIds.includes(agentId) ||
      !actor ||
      !account ||
      task.status === "blocked" ||
      task.status === "handed-off" ||
      task.status === "done" ||
      task.status === "cancelled"
    )
      throw Error(t.unavailable);
    if (busy.current) throw Error(n.busy);
    busy.current = true;
    setRunning(taskId);
    try {
      const sub = purpose.subgoals?.find((g) => g.id === task.goalId);
      const skillBlocks = await ports.skillInstructions(actor.id, language);
      const message = [
        agentContext(actor, language),
        skillBlocks,
        "Produce the requested work as a written deliverable. Use only the provided context. If data is missing say exactly what is missing. Never claim to have performed an external action, moved funds or placed a trade.",
        JSON.stringify({
          goal: purpose.title,
          subgoal: sub?.title,
          reason: sub?.reason,
          task: task.title,
          detail: task.detail,
          dueOn: task.dueOn,
        }),
      ]
        .filter(Boolean)
        .join("\n");
      const text = await call(account, actor, message, [], task.title);
      const latest = live.current.purpose;
      const stored = latest.tasks.find((w) => w.id === taskId);
      if (!stored || JSON.stringify(stored) !== JSON.stringify(task) || latest.title !== purpose.title)
        throw Error(n.changed);
      const tasks = latest.tasks.map((row) =>
        row.id !== taskId
          ? row
          : { ...row, status: "active" as const, output: { agentId, text, at: Date.now() } },
      );
      if (!(await server.put("workspace/assignments", server.assignments({ ...latest, tasks }))))
        throw Error(t.failed);
      live.current.update({ ...latest, tasks });
    } finally {
      busy.current = false;
      setRunning(undefined);
    }
  }
  async function run(taskId: string, agentId: string) {
    const locks = navigator.locks;
    if (!locks) return execute(taskId, agentId);
    await locks.request("hh-work-" + taskId, { ifAvailable: true }, async (lock) => {
      if (!lock) throw Error(n.busy);
      await execute(taskId, agentId);
    });
  }
  return { running, run, ask, call };
}
