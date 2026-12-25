import type { Directory } from "@contract";
import type { Language } from "#locale";
import { read, save } from "#storage";
import { restoredCrew } from "./staffing";

/** The crew directory the client remembers, repaired by the crew rules. */
export function savedTeam(): Directory {
  return restoredCrew(read("directory") as Directory | null);
}

/** Saves the crew: to the project when there is one, else into this browser's memory. Resolves `true` once the crew is
 * kept, `false` when the project refused the write. */
export function saveTeam(
  server: { put(key: "shared/crew", value: Directory, quiet?: boolean): Promise<boolean> } | undefined,
  data: Directory,
  quiet?: boolean,
): Promise<boolean> {
  if (server) return server.put("shared/crew", data, quiet);
  save("directory", data);
  return Promise.resolve(true);
}

/** The crew record to save so that it says the ship's language, when it does not yet. A page where nobody chose a
 * language opens in English, so English is written only once it is `picked` on the open page. */
export function inLanguage(saved: Directory | undefined, language: Language, picked: boolean): Directory | undefined {
  return saved && saved.locale !== language && (picked || language !== "en") ? { ...saved, locale: language } : undefined;
}
