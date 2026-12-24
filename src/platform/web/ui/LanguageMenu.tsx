import { Languages } from "lucide-react";
import { languages, useLocale, type Language } from "#locale";
import { SelectControl, type SelectOption } from "./Select";
import styles from "./language.module.css";

const keys = Object.keys(languages) as Language[];
const options: readonly SelectOption[] = keys.map((key) => ({ value: key, label: languages[key] }));
const label = { en: "Language", ru: "Язык", "pt-BR": "Idioma" };

export function LanguageMenu() {
  const { language, setLanguage } = useLocale();
  return (
    <SelectControl
      variant="language"
      wrapperClassName={styles.menu}
      value={language}
      options={options}
      onChange={(next) => setLanguage(next as Language)}
      aria-label={label[language]}
      triggerAriaLabel={label[language] + ", " + languages[language]}
      leading={<Languages size={17} aria-hidden="true" />}
      optionLang={(value) => value}
    />
  );
}
