import { createContext, useContext, useLayoutEffect, useState, type ReactNode } from "react";

export const languages = { en: "English", ru: "Русский", "pt-BR": "Português (Brasil)" } as const;
export type Language = keyof typeof languages;
export type Copy<T> = Readonly<Record<Language, T>>;
const key = "hornhoof.locale.v1";
export function languageFor(value: unknown): Language {
  return typeof value === "string" && Object.hasOwn(languages, value) ? (value as Language) : "en";
}
export function initialLanguage(): Language {
  try {
    return languageFor(localStorage.getItem(key));
  } catch {
    return "en";
  }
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

const Locale = createContext<{ language: Language; setLanguage: (language: Language) => void }>({
  language: "en",
  setLanguage: () => {},
});
export function LocaleProvider({ children, initial }: { children: ReactNode; initial?: Language }) {
  const [language, change] = useState<Language>(initial ?? initialLanguage);
  function setLanguage(value: Language) {
    selected = value;
    change(value);
  }
  useLayoutEffect(() => {
    selected = language;
    document.documentElement.lang = language;
    document.documentElement.dir = "ltr";
    try {
      localStorage.setItem(key, language);
    } catch {
      /* Private browsing can disable storage. */
    }
  }, [language]);
  return <Locale.Provider value={{ language, setLanguage }}>{children}</Locale.Provider>;
}
export function useLocale() {
  return useContext(Locale);
}
export function useCopy<T>(copy: Copy<T>): T {
  return copy[useLocale().language];
}
