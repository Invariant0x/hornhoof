import { currentLanguage, type Language } from "#locale";
import { LETTER_CODES } from "./attachments";
import { mediaCopy } from "./mediaCopy";
import { workChatCopy } from "./workChatCopy";

const SEND = ["noSubscription", "noAccess", "paused", "unavailable"] as const;
const FILE: ReadonlySet<string> = new Set(["media_too_large", "quota_exceeded"]);

/** Why a letter did not go, by the code of its refusal: never empty, so that nothing happens silently. */
export function refusalWords(code: string | undefined, language: Language = currentLanguage()): string {
  const t = workChatCopy[language];
  const why = SEND.find((known) => known === code);
  if (why) return t[why];
  if (code && LETTER_CODES.has(code)) return mediaCopy[language].sendRefused(code);
  return code && FILE.has(code) ? mediaCopy[language].refused(code) : t.notSent;
}
