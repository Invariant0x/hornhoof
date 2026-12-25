import { read } from "#storage";
import { defaults, type Config } from "./model";

// A name with a control character or a direction override cannot be shown safely (it goes into the window title):
// the same set the server refuses in the host name (logic/api.rs).
const UNSAFE = /[\p{Cc}\u202A-\u202E\u2066-\u2069]/u;

/**
 * The settings the client remembers. The name and the star motion are read apart: one that cannot be used leaves the other as it was
 * saved. A name kept under an older rule (too short, a symbol) stays, trimmed, because it is still the person's and still editable;
 * only an empty, over-long or unsafe one falls back. Nothing else of an older document (its limits) is carried on. A document that is not an
 * object gives the defaults.
 */
export function config(): Config {
  const settings = read("settings");
  if (typeof settings !== "object" || settings === null || Array.isArray(settings)) return defaults;
  const { name, motion } = { name: Reflect.get(settings, "name"), motion: Reflect.get(settings, "motion") };
  const kept = typeof name === "string" ? name.trim() : "";
  return {
    name: kept && [...kept].length <= 32 && !UNSAFE.test(kept) ? kept : defaults.name,
    motion: typeof motion === "boolean" ? motion : defaults.motion,
  };
}

/** The settings a project starts with: stored ones, and the ship's name from the project or the pending hull.
 *  A hosted project without either has no name yet (""): its owner names it; "Keel" is never put in its place. */
export function startingSettings<S extends { name: string }>(
  stored: S,
  hosted: boolean,
  names: { saved?: string; pendingHull?: string },
): S {
  return { ...stored, name: hosted ? (names.saved ?? names.pendingHull ?? "") : stored.name };
}
