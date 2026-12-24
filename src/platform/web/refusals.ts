import { errorText } from "./api";
import { currentLanguage, type Copy } from "./ui/locale";

/**
 * The platform's own words for the refusal codes its server sends (NEED §29), by interface language. A code
 * missing here falls back to the server's text, so a new code never shows nothing.
 */
export const refusals: Copy<Readonly<Record<string, string>>> = {
  en: { revision_conflict: "Someone else has updated this. Check the changes." },
  ru: { revision_conflict: "Данные обновлены другим участником. Проверьте изменения." },
  "pt-BR": { revision_conflict: "Outra pessoa atualizou estes dados. Confira as alterações." },
};

/** The text of a refusal in the current interface language, else the server's text, else `fallback`. */
export function refusalText(error: unknown, fallback: string): string {
  return errorText(error, refusals[currentLanguage()], fallback);
}
