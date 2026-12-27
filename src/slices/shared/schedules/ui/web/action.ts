// The self-schedule tool an agent may use in chat: the instruction it is given and the strict reader of
// its JSON reply. The host saves it as it comes.

const MAX_ORDER_CHARS = 2000;
const MAX_MIN_INTERVAL = 43200;
const DAILY_AT_RE = /^(?:[01]\d|2[0-3]):[0-5]\d$/;
const SCHEDULE_PROMPT =
  'Schedule tool. For a reminder or timer, reply with ONE JSON object instead of plain text: {"action":"schedule","order":"...","minutes":15} or {"action":"schedule","order":"...","at":"09:00"} (the captain’s local time of day). The order is plain text up to 2000 chars. For a colleague add "for":"their name or id". A one-time reminder or check is "once":true; a repeating one goes without it.';

export function scheduleToolPrompt(): string {
  return SCHEDULE_PROMPT;
}

export type ParsedSchedule =
  | { matched: false }
  | { matched: true; ok: false }
  | { matched: true; ok: true; order: string; minutes?: number; at?: string; timeZone?: string; once?: true; for?: string };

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
 * `localZone` is the captain's IANA zone (the browser's by default): a daily time is of it.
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
  // Only the fields below are read: what else the agent wrote does not spoil the answer.
  const { for: whom, once } = parsed;
  if (once !== undefined && typeof once !== "boolean") return { matched: true, ok: false };
  const extra = {
    ...(typeof whom === "string" && whom.trim() && { for: whom.trim() }),
    ...(once === true && { once }),
  };
  if (typeof parsed.order !== "string") return { matched: true, ok: false };
  const order = plain(parsed.order);
  if (!order || Array.from(order).length > MAX_ORDER_CHARS) {
    return { matched: true, ok: false };
  }
  if (typeof parsed.at === "string") {
    const at = parsed.at.trim();
    if (!DAILY_AT_RE.test(at)) return { matched: true, ok: false };
    return { matched: true, ok: true, order, at, timeZone: localZone, ...extra };
  }
  const mins = parsed.minutes;
  if (typeof mins !== "number" || !Number.isInteger(mins) || mins < 1 || mins > MAX_MIN_INTERVAL) {
    return { matched: true, ok: false };
  }
  return { matched: true, ok: true, order, minutes: mins, ...extra };
}
