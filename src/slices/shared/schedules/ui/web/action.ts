// The self-schedule tool an agent may use in chat: the instruction it is given and the strict reader of
// its JSON reply. The host saves it as it comes.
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
  en: 'Schedule tool. For a recurring reminder or timer, reply with ONE JSON object instead of plain text: {"action":"schedule","order":"...","minutes":15} or {"action":"schedule","order":"...","at":"09:00"} (the captain’s local time of day). The order is plain text up to 2000 chars. For a colleague add "for":"their name or id".',
  ru: 'Инструмент расписания. Чтобы поставить повторяющийся таймер, ответь ОДНИМ JSON-объектом вместо текста: {"action":"schedule","order":"...","minutes":15} или {"action":"schedule","order":"...","at":"09:00"} (местное время капитана). Поручение обычным текстом до 2000 символов. Для коллеги добавь "for":"имя или id".',
  "pt-BR":
    'Ferramenta de agendamento. Para um temporizador recorrente, responda com UM objeto JSON em vez de texto: {"action":"schedule","order":"...","minutes":15} ou {"action":"schedule","order":"...","at":"09:00"} (horário local do capitão). A ordem é texto simples até 2000 caracteres. Para um colega acrescente "for":"nome ou id".',
};

export function scheduleToolPrompt(language: Language = "en"): string {
  return SCHEDULE_PROMPTS[language] ?? SCHEDULE_PROMPTS.en;
}

function hasExactKeys(obj: Record<string, unknown>, allowed: readonly string[]): boolean {
  const keys = Object.keys(obj);
  return keys.length === allowed.length && keys.every((k) => allowed.includes(k));
}

export type ParsedSchedule =
  | { matched: false }
  | { matched: true; ok: false }
  | { matched: true; ok: true; order: string; minutes?: number; at?: string; timeZone?: string; for?: string };

export type TextGuards = { plain: (text: string) => string };

export function browserZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

/**
 * `guards` is the host's text hygiene (control characters), shared with the meeting protocol.
 * `localZone` is the captain's IANA zone (the browser's by default), used when the agent names none.
 */
export function parseScheduleAction(
  raw: string,
  { plain }: TextGuards,
  localZone: string = browserZone(),
): ParsedSchedule {
  if (typeof raw !== "string") return { matched: false };
  const text = plain(raw);
  if (!text || text[0] !== "{") return { matched: false };
  // Text that starts with "{" parses into an object or not at all.
  let parsed: Record<string, unknown>;
  try {
    parsed = JSON.parse(text);
  } catch {
    return { matched: false };
  }
  if (parsed.action !== "schedule") return { matched: false };
  const { for: whom, ...own } = parsed;
  parsed = own;
  const colleague = typeof whom === "string" && whom.trim() ? { for: whom.trim() } : {};
  if (typeof parsed.order !== "string") return { matched: true, ok: false };
  const order = plain(parsed.order);
  if (!order || Array.from(order).length > MAX_ORDER_CHARS) {
    return { matched: true, ok: false };
  }
  if (hasExactKeys(parsed, SCHEDULE_INTERVAL_KEYS)) {
    const mins = parsed.minutes;
    if (typeof mins !== "number" || !Number.isInteger(mins) || mins < 1 || mins > MAX_MIN_INTERVAL) {
      return { matched: true, ok: false };
    }
    return { matched: true, ok: true, order, minutes: mins, ...colleague };
  }
  const local = hasExactKeys(parsed, SCHEDULE_LOCAL_KEYS);
  if (local || hasExactKeys(parsed, SCHEDULE_DAILY_KEYS)) {
    const at = typeof parsed.at === "string" ? parsed.at.trim() : "";
    const timeZone = local ? localZone : typeof parsed.timeZone === "string" ? parsed.timeZone.trim() : "";
    if (!DAILY_AT_RE.test(at) || !TIMEZONE_RE.test(timeZone)) {
      return { matched: true, ok: false };
    }
    return { matched: true, ok: true, order, at, timeZone, ...colleague };
  }
  return { matched: true, ok: false };
}
