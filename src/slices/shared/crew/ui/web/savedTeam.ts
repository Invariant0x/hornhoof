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

/** The crew record to save with what the captain's page tells the ship: a new language (the first one it gets, or
    one `picked` by hand on the open page) and the time zone its browser is in. */
export function inLanguage(saved: Directory | undefined, language: Language, picked: boolean, timeZone: string): Directory | undefined {
  if (!saved) return undefined;
  const locale = picked || !saved.locale ? language : saved.locale;
  return saved.locale !== locale || saved.timeZone !== timeZone ? { ...saved, locale, timeZone } : undefined;
}
