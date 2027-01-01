import { createContext, useContext, useLayoutEffect, useState, type ReactNode } from "react";

export { whyText, whyWords, type WhyWords } from "../why";

export const languages = { en: "English", ru: "Русский", "pt-BR": "Português (Brasil)" } as const;
export type Language = keyof typeof languages;
export type Copy<T> = Readonly<Record<Language, T>>;
const key = "hornhoof.locale.v2";
export function languageFor(value: unknown): Language {
  return typeof value === "string" && Object.hasOwn(languages, value) ? (value as Language) : "en";
}
/** Only what the person chose by hand is kept. */
function chosenLanguage(): Language | undefined {
  try {
    const value = localStorage.getItem(key);
    return value ? languageFor(value) : undefined;
  } catch {
    return undefined;
  }
}
function browserLanguage(): Language {
  const tag = typeof navigator === "undefined" ? "" : String(navigator.language);
  return tag.startsWith("pt") ? "pt-BR" : languageFor(tag.split("-")[0]);
}
/** The person's choice in this browser, else the open ship's language, else the browser's, else English. */
export function pageLanguage(chosen: Language | undefined, ship?: string): Language {
  return chosen ?? (ship ? languageFor(ship) : browserLanguage());
}
export function initialLanguage(): Language {
  return pageLanguage(chosenLanguage());
}
let selected = initialLanguage();
export function currentLanguage() {
  return selected;
}
export function labels(bundle: Readonly<Record<string, readonly [string, string]>>) {
  return (source: string, language: Language = currentLanguage()) => {
    const pair = bundle[source];
    if (!pair || language === "ru") return source;
    return pair[language === "pt-BR" ? 1 : 0];
  };
}

export function fillTemplate(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) => String(vars[key] ?? ""));
}

export function formatNumber(value: number, language: Language): string {
  const locale = language === "ru" ? "ru-RU" : language === "pt-BR" ? "pt-BR" : "en-US";
  return new Intl.NumberFormat(locale).format(value);
}

const Locale = createContext<{ language: Language; setLanguage: (language: Language) => void; follow: (ship: string) => void }>({
  language: "en",
  setLanguage: () => {},
  follow: () => {},
});
export function LocaleProvider({ children, initial }: { children: ReactNode; initial?: Language }) {
  const [chosen, choose] = useState(() => initial ?? chosenLanguage());
  const [ship, follow] = useState("");
  const language = pageLanguage(chosen, ship);
  selected = language;
  function setLanguage(value: Language) {
    selected = value;
    choose(value);
    try {
      localStorage.setItem(key, value);
    } catch {
      // The choice still works for this visit when storage is unavailable.
    }
  }
  useLayoutEffect(() => {
    document.documentElement.lang = language;
    document.documentElement.dir = "ltr";
  }, [language]);
  return <Locale.Provider value={{ language, setLanguage, follow }}>{children}</Locale.Provider>;
}
/** The open ship's language, for a person who chose none here. Set before the first paint. */
export function useShipLanguage(ship: string | undefined) {
  const { follow } = useContext(Locale);
  useLayoutEffect(() => follow(ship ?? ""), [follow, ship]);
}
export function useLocale() {
  return useContext(Locale);
}
export function useCopy<T>(copy: Copy<T>): T {
  return copy[useLocale().language];
}
