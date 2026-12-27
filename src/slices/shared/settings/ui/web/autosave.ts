import { saveResult, submission, type Config } from "./model";

export type SaveSettings = (settings: Config) => boolean | Promise<boolean>;
export type SettingsError = "invalid" | "failed";

/** One write at a time. While saving, keep only the latest edit, even when it restores the old name. */
export function autosave(
  initial: Config,
  host: () => { participant: boolean; onSave?: SaveSettings },
  report: (error?: SettingsError) => void,
) {
  let saved = initial;
  let pending: Config | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let busy = false;

  function receive(value: Config) {
    if (busy || pending || (saved.name === value.name && saved.motion === value.motion)) return false;
    saved = value;
    return true;
  }

  async function flush() {
    clearTimeout(timer);
    timer = undefined;
    if (busy || !pending) return;
    const { participant, onSave } = host();
    if (!onSave) return;
    const draft = pending;
    pending = undefined;
    const valid = submission(draft, saved, participant);
    // A partial name must neither rename the ship nor stop the local motion switch.
    const next = valid ?? { ...saved, motion: draft.motion };
    const invalid = !valid && draft.name !== saved.name;
    const changed = saved.name !== next.name || saved.motion !== next.motion;
    busy = true;
    const ok = !changed || (await saveResult(onSave, next)) === "saved";
    if (ok) saved = next;
    else if (saved.name !== next.name && saved.motion !== next.motion) {
      // Nor does a name that was not saved.
      const local = { ...saved, motion: next.motion };
      if ((await saveResult(onSave, local)) === "saved") saved = local;
    }
    busy = false;
    if (pending) {
      if (timer === undefined) void flush();
      return;
    }
    if (!ok) pending = draft;
    report(!ok ? "failed" : invalid ? "invalid" : undefined);
  }

  function change(next: Config, immediate = false) {
    pending = next;
    clearTimeout(timer);
    report();
    if (immediate) void flush();
    else timer = setTimeout(flush, 400);
  }

  return { change, flush, receive };
}
