// The self-schedule tool an agent may use in chat: the instruction it is given and the strict reader of
// its JSON reply. A proposal still needs the captain's confirmation before the schedule is saved.
import type { Language } from "#locale";

const MAX_ORDER_CHARS = 2000;
const MAX_MIN_INTERVAL = 43200;
const DAILY_AT_RE = /^(?:[01]\d|2[0-3]):[0-5]\d$/;
const TIMEZONE_RE = /^[A-Za-z0-9_/+.-]{1,64}$/;
const SCHEDULE_INTERVAL_KEYS = ["action", "order", "minutes"] as const;
const SCHEDULE_DAILY_KEYS = ["action", "order", "at", "timeZone"] as const;
// The agent does not know where the captain is: a daily time without a zone is the captain's local time.
const SCHEDULE_LOCAL_KEYS = ["action", "order", "at"] as const;

const SCHEDULE_PROMPTS: Record<Language, string> = {
  en: 'Optional self-schedule tool. Only if the captain asks for a recurring reminder or timer for you, reply with ONE JSON object instead of plain text: {"action":"schedule","order":"...","minutes":15} or {"action":"schedule","order":"...","at":"09:00"} (the captain’s local time of day). Only your own role, plain text order up to 2000 chars, no secrets, no extra keys. It requires captain confirmation before saving.',
  ru: 'Необязательный инструмент расписания. Только если капитан просит поставить тебе повторяющийся таймер, ответь ОДНИМ JSON-объектом вместо текста: {"action":"schedule","order":"...","minutes":15} или {"action":"schedule","order":"...","at":"09:00"} (местное время капитана). Только для своей роли, поручение до 2000 символов, без секретов и лишних ключей. Сохранение требует подтверждения капитана.',
  "pt-BR":
    'Ferramenta opcional de agendamento próprio. Só se o capitão pedir um temporizador recorrente para você, responda com UM objeto JSON em vez de texto: {"action":"schedule","order":"...","minutes":15} ou {"action":"schedule","order":"...","at":"09:00"} (horário local do capitão). Apenas para seu próprio papel, texto até 2000 caracteres, sem segredos e sem chaves extras. Requer confirmação do capitão.',
};

export function scheduleToolPrompt(language: Language = "en"): string {
  return SCHEDULE_PROMPTS[language] ?? SCHEDULE_PROMPTS.en;
}


function isPlainObject(value: unknown): value is Record<string, unknown> {
  return (
    typeof value === "object" &&
    value !== null &&
    !Array.isArray(value) &&
    Object.getPrototypeOf(value) === Object.prototype
  );
}

function hasExactKeys(obj: Record<string, unknown>, allowed: readonly string[]): boolean {
  const keys = Object.keys(obj);
  return keys.length === allowed.length && keys.every((k) => allowed.includes(k));
}

export type ParsedSchedule =
  | { matched: false }
  | { matched: true; ok: false }
  | { matched: true; ok: true; order: string; minutes?: number; at?: string; timeZone?: string };

export type TextGuards = { plain: (text: string) => string; sensitive: (text: string) => boolean };

/** `guards` is the host's text hygiene (control characters, secrets), shared with the meeting protocol. */
export function browserZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

/** `localZone` is the captain's IANA zone (the browser's by default), used when the agent names none. */
export function parseScheduleAction(
  raw: string,
  { plain, sensitive }: TextGuards,
  localZone: string = browserZone(),
): ParsedSchedule {
  if (typeof raw !== "string") return { matched: false };
  const text = plain(raw);
  if (!text || text[0] !== "{") return { matched: false };
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return { matched: false };
  }
  if (!isPlainObject(parsed) || parsed.action !== "schedule") return { matched: false };
  if (typeof parsed.order !== "string") return { matched: true, ok: false };
  const order = plain(parsed.order);
  if (!order || Array.from(order).length > MAX_ORDER_CHARS || sensitive(order)) {
    return { matched: true, ok: false };
  }
  if (hasExactKeys(parsed, SCHEDULE_INTERVAL_KEYS)) {
    const mins = parsed.minutes;
    if (typeof mins !== "number" || !Number.isInteger(mins) || mins < 1 || mins > MAX_MIN_INTERVAL) {
      return { matched: true, ok: false };
    }
    return { matched: true, ok: true, order, minutes: mins };
  }
  const local = hasExactKeys(parsed, SCHEDULE_LOCAL_KEYS);
  if (local || hasExactKeys(parsed, SCHEDULE_DAILY_KEYS)) {
    const at = typeof parsed.at === "string" ? parsed.at.trim() : "";
    const timeZone = local ? localZone : typeof parsed.timeZone === "string" ? parsed.timeZone.trim() : "";
    if (!DAILY_AT_RE.test(at) || !TIMEZONE_RE.test(timeZone)) {
      return { matched: true, ok: false };
    }
    return { matched: true, ok: true, order, at, timeZone };
  }
  return { matched: true, ok: false };
}
