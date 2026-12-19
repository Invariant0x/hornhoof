import { read } from "#storage";
import { defaults, normalise, type Config } from "./view";

/** The settings the client remembers; anything unreadable falls back to the defaults. */
export function config(): Config {
  const settings = read("settings");
  if (typeof (settings as Config | null)?.name !== "string") return defaults;
  return normalise(settings as Config) ?? defaults;
}

/** The settings a project starts with: stored ones, and the ship's name from the project, the pending hull or "Keel". */
export function startingSettings<S extends { name: string }>(
  stored: S,
  hosted: boolean,
  names: { saved?: string; pendingHull?: string },
): S {
  return { ...stored, name: hosted ? (names.saved ?? names.pendingHull ?? "Keel") : stored.name };
}
