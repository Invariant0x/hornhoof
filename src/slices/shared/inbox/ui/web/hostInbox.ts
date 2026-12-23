import { useCallback, useEffect, useMemo, useRef } from "react";
import { useLocale, type Language } from "#locale";
import type { Connection, Directory, Member, ReplySchema } from "@contract";
import { createInbox, type HistoryEntry, type InboxController } from "./delivery";
import { joinPrompts } from "./prompts";
export type { HistoryEntry };

type Msg = { role: "user" | "assistant"; text: string };
/** A meeting turn handed to an agent (the meeting slice's own `Delivery` has these fields). */
type MeetingDelivery = {
  id: string;
  recipientId: string;
  entry: string;
  publicText: string;
  mode: "chat" | "summary" | "reply";
  history: readonly Msg[];
  signal?: AbortSignal;
  senderId?: string;
  scope?: string;
  participants: readonly { id: string; name: string }[];
};
type DirectedReply = string | { text: string; recipientId?: string };

/** What the host delivery needs from other slices and from the host's wording; the host supplies it. */
export type HostInboxPorts = {
  activeAccount: (directory: Directory, member?: Member) => Connection | undefined;
  agentContext: (member: Member, language: Language) => string;
  skillInstructions: (agentId: string, language: Language, signal?: AbortSignal) => Promise<string>;
  meetingToolPrompt: (directory: Directory, language: Language, senderId?: string) => string;
  parseMeetingTurnReply: (
    raw: string,
    directory: Directory,
    actorId: string,
    participants: readonly { id: string; name: string }[],
    mode: MeetingDelivery["mode"],
  ) => { ok: true; reply: DirectedReply } | { ok: false };
  messages: { paused: string; cancelled: string; failed: string; unavailable: string; noAccess: string };
};

const VALID_ID_RE = /^[a-zA-Z0-9_-]{1,64}$/;
const MAX_HISTORY_TEXT = 16_000;
const MAX_HISTORY_ITEMS = 240;

type ExecutionBridge = {
  ask: (
    id: string,
    entry: string,
    history: readonly Msg[],
    signal?: AbortSignal,
    instructions?: string,
    displayMessage?: string,
    requestId?: string,
  ) => Promise<string>;
  call: (
    account: Connection,
    person: Member,
    message: string,
    history?: readonly Msg[],
    displayMessage?: string,
    external?: AbortSignal,
    responseSchema?: ReplySchema,
    requestId?: string,
  ) => Promise<string>;
};

// plan: подсказка для ask; command: полный промпт для call.
type PromptOverride =
  | { kind: "plan" | "dialogue"; instructions: string }
  | { kind: "command" | "dialogue" | "opening"; prompt: string; responseSchema?: ReplySchema };

export type DirectDeliveryParams = {
  id: string;
  recipientId: string;
  entry: string;
  history: readonly HistoryEntry[];
  instructions?: string;
  senderId?: string;
  scope?: string;
  source?: string;
  signal?: AbortSignal;
  onTaken?: () => void;
};

export type OfficerMissionParams = {
  id: string;
  recipientId: string;
  prompt: string;
  visible: string;
  history: readonly HistoryEntry[];
  senderId?: string;
  dialogue?: boolean;
  opening?: boolean;
  responseSchema?: ReplySchema;
  signal?: AbortSignal;
};

function makeAbortError(message: string) {
  const err = new Error(message);
  err.name = "AbortError";
  return err;
}

function cleanText(text: string): string {
  let out = "";
  const normalized = text.replace(/\r\n?/g, "\n");
  for (let i = 0; i < normalized.length; i += 1) {
    const code = normalized.charCodeAt(i);
    if ((code < 0x20 && code !== 0x09 && code !== 0x0a) || code === 0x7f) continue;
    out += normalized[i] ?? "";
  }
  return out.trim();
}

export function sanitizePublicHistory(history: readonly HistoryEntry[]): HistoryEntry[] {
  const out: HistoryEntry[] = [];
  for (const item of history.slice(-MAX_HISTORY_ITEMS)) {
    if (item.role !== "user" && item.role !== "assistant") continue;
    const text = cleanText(item.text);
    if (!text) continue;
    out.push({
      role: item.role,
      text: text.length > MAX_HISTORY_TEXT ? text.slice(0, MAX_HISTORY_TEXT) : text,
    });
  }
  return out;
}

function validSenderId(senderId?: string): string | undefined {
  const trimmed = senderId?.trim();
  return trimmed && VALID_ID_RE.test(trimmed) ? trimmed : undefined;
}

// Ключ только по получателю и id запроса, никогда по тексту.
function overrideKey(recipientId: string, requestId: string): string {
  return `${recipientId}\u0000${requestId}`;
}

function overrideFields(override?: PromptOverride) {
  if (!override) return {};
  return {
    hasOverride: true as const,
    deliveryKind: override.kind,
    ...("instructions" in override ? { instruction: override } : {}),
  };
}

function validateSendReady(
  current: { enabled: boolean; paused: boolean; directory: Directory; t: HostInboxPorts["messages"] },
  inbox: InboxController | undefined,
  activeAccount: HostInboxPorts["activeAccount"],
  recipientId: string,
  signal?: AbortSignal,
): Error | null {
  if (current.paused) return Error(current.t.paused);
  if (!current.enabled || !inbox) return Error(current.t.noAccess);
  if (signal?.aborted) return makeAbortError(current.t.cancelled);
  const actor = current.directory.members.find((m) => m.id === recipientId);
  if (!actor || actor.kind !== "agent" || !activeAccount(current.directory, actor)) {
    return Error(current.t.unavailable);
  }
  return null;
}

export function useInboxDelivery({
  enabled,
  paused,
  directory,
  execution,
  onOwnerAction,
  ports,
}: {
  onOwnerAction?: (agentId: string) => void;
  enabled: boolean;
  paused: boolean;
  directory: Directory;
  execution: ExecutionBridge;
  ports: HostInboxPorts;
}) {
  const { language } = useLocale();
  const t = ports.messages;
  const { activeAccount, agentContext, meetingToolPrompt, parseMeetingTurnReply } = ports;
  const stateRef = useRef({ enabled, paused, directory, execution, language, t, onOwnerAction });
  stateRef.current = { enabled, paused, directory, execution, language, t, onOwnerAction };

  const inflightRef = useRef(new Set<AbortController>());
  const overridesRef = useRef(new Map<string, PromptOverride>());
  const inflightPromisesRef = useRef(new Map<string, Promise<string>>());

  const inbox = useMemo<InboxController | undefined>(() => {
    if (!enabled) return undefined;
    return createInbox({
      directory: () => stateRef.current.directory,
      onOwnerAction: (id) => stateRef.current.onOwnerAction?.(id),
      ask: async (
        recipientId: string,
        entry: string,
        history: readonly HistoryEntry[],
        signal?: AbortSignal,
        letter?: { requestId: string; letterId?: string; hasOverride?: boolean; instruction?: unknown; crewContext?: string },
      ) => {
        const current = stateRef.current;
        if (current.paused) throw Error(current.t.paused);
        if (signal?.aborted) throw makeAbortError(current.t.cancelled);

        let override: PromptOverride | undefined;
        if (letter?.hasOverride === true) {
          override =
            overridesRef.current.get(overrideKey(recipientId, letter.letterId ?? letter.requestId)) ??
            (letter.instruction as PromptOverride | undefined);
          // Восстановление специализированного письма без инструкции: явная ошибка.
          if (!override) throw Error(current.t.failed);
        }

        if (override && "prompt" in override) {
          const actor = current.directory.members.find((m) => m.id === recipientId);
          const sub = activeAccount(current.directory, actor);
          if (!actor || !sub) throw Error(current.t.unavailable);
          if (letter?.crewContext && !override.responseSchema)
            override = { ...override, prompt: joinPrompts(override.prompt, letter.crewContext) };
          return current.execution.call(sub, actor, override.prompt, history, entry, signal, override.responseSchema, letter?.requestId);
        }
        return current.execution.ask(
          recipientId,
          entry,
          history,
          signal,
          joinPrompts(override?.instructions ?? "", letter?.crewContext ?? ""),
          entry,
          letter?.requestId,
        );
      },
    });
  }, [enabled]);

  useEffect(() => {
    const active = inflightRef.current;
    const overrides = overridesRef.current;
    const promises = inflightPromisesRef.current;
    return () => {
      for (const controller of active) controller.abort();
      active.clear();
      overrides.clear();
      promises.clear();
      inbox?.dispose();
    };
  }, [inbox]);

  useEffect(() => {
    if (!paused) return;
    for (const controller of inflightRef.current) controller.abort();
    inflightRef.current.clear();
    overridesRef.current.clear();
    inflightPromisesRef.current.clear();
  }, [paused]);

  const sendViaInbox = useCallback(
    (
      params: {
        id: string;
        recipientId: string;
        entry: string;
        history: readonly HistoryEntry[];
        senderId?: string;
        scope?: string;
        source?: string;
        signal?: AbortSignal;
        onTaken?: () => void;
      },
      override?: PromptOverride,
    ): Promise<string> => {
      const current = stateRef.current;
      const bad = validateSendReady(current, inbox, activeAccount, params.recipientId, params.signal);
      if (bad || !inbox) return Promise.reject(bad ?? Error(current.t.noAccess));
      const publicEntry = cleanText(params.entry);
      if (!publicEntry) return Promise.reject(Error(current.t.failed));
      // Активный id: общий промис для plain и override, инструкция первой заявки не меняется.
      const key = overrideKey(params.recipientId, params.id);
      const existingPromise = inflightPromisesRef.current.get(key);
      if (existingPromise) return existingPromise;
      const localAbort = new AbortController();
      const signal = params.signal ? AbortSignal.any([localAbort.signal, params.signal]) : localAbort.signal;
      inflightRef.current.add(localAbort);
      if (override) overridesRef.current.set(key, override);
      const promise = inbox
        .deliver({
          id: params.id,
          recipientId: params.recipientId,
          entry: publicEntry,
          history: sanitizePublicHistory(params.history),
          signal,
          senderId: validSenderId(params.senderId),
          scope: params.scope,
          source: params.source,
          onTaken: params.onTaken,
          ...overrideFields(override),
        })
        .catch((error) => {
          if (stateRef.current.paused) throw Error(stateRef.current.t.paused);
          if (params.signal?.aborted) throw makeAbortError(stateRef.current.t.cancelled);
          throw error;
        })
        .finally(() => {
          inflightRef.current.delete(localAbort);
          if (inflightPromisesRef.current.get(key) === promise) inflightPromisesRef.current.delete(key);
          if (override && overridesRef.current.get(key) === override) overridesRef.current.delete(key);
        });
      inflightPromisesRef.current.set(key, promise);
      return promise;
    },
    [inbox],
  );

  const deliverDirect = useCallback(
    (params: DirectDeliveryParams): Promise<string> => {
      const sender = validSenderId(params.senderId);
      const direct = sender && params.source === "captain" && params.scope === `direct:${sender}`;
      return sendViaInbox(
        params,
        params.instructions
          ? { kind: direct ? "dialogue" : "plan", instructions: params.instructions }
          : undefined,
      );
    },
    [sendViaInbox],
  );

  const deliverOfficerMission = useCallback(
    (params: OfficerMissionParams): Promise<string> => {
      const sender = validSenderId(params.senderId);
      if (params.opening && !sender) return Promise.reject(Error(stateRef.current.t.failed));
      const direct = (params.dialogue || params.opening) && sender;
      return sendViaInbox(
        {
          id: params.id,
          recipientId: params.recipientId,
          entry: params.visible,
          history: params.history,
          senderId: sender,
          scope: direct ? `direct:${sender}` : "mission",
          source: "captain",
          signal: params.signal,
        },
        {
          kind: params.opening ? "opening" : direct ? "dialogue" : "command",
          prompt: params.prompt,
          ...(params.responseSchema ? { responseSchema: params.responseSchema } : {}),
        },
      );
    },
    [sendViaInbox],
  );

  const deliverMeeting = useCallback(
    async (message: MeetingDelivery): Promise<DirectedReply> => {
      const current = stateRef.current;
      const actor = current.directory.members.find((m) => m.id === message.recipientId && m.kind === "agent");
      if (!actor || !activeAccount(current.directory, actor)) {
        throw Error(current.t.unavailable);
      }
      const skillBlocks = current.enabled
        ? await ports.skillInstructions(actor.id, "en", message.signal)
        : "";
      const prompt = [
        agentContext(actor, current.language),
        skillBlocks,
        message.entry,
        message.mode === "chat"
          ? meetingToolPrompt(current.directory, "en", message.recipientId)
          : "",
      ]
        .filter(Boolean)
        .join("\n\n");

      const raw = await sendViaInbox(
        {
          id: `meeting_${message.id}`,
          recipientId: message.recipientId,
          entry: message.publicText,
          history: message.history,
          senderId: message.senderId,
          scope: message.scope,
          source: "meeting",
          signal: message.signal,
        },
        { kind: "command", prompt },
      );

      const parsed = parseMeetingTurnReply(
        raw,
        stateRef.current.directory,
        message.recipientId,
        message.participants,
        message.mode,
      );
      if (!parsed.ok) return "";
      return parsed.reply;
    },
    [sendViaInbox],
  );

  return { inbox, deliverDirect, deliverOfficerMission, deliverMeeting };
}
