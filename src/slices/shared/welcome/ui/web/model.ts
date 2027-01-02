const MIN_LENGTH = 2;
const MAX_LENGTH = 32;
const ALLOWED = /^[\p{L}\p{N} -]+$/u;
const HAS_ALNUM = /[\p{L}\p{N}]/u;

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** Ship name: trimmed, 2..32 Unicode characters, letters/digits/space/hyphen, at least one letter or digit. */
export function validName(s: string): boolean {
  const t = s.trim();
  const len = Array.from(t).length;
  if (len < MIN_LENGTH || len > MAX_LENGTH) return false;
  return ALLOWED.test(t) && HAS_ALNUM.test(t);
}

/** `password` is there while the owner is not registered yet. It is never kept in the draft. */
export type Profile = { name: string; email: string; ship: string; password?: string };
export type ProfileProblem = "shipError" | "nameError" | "emailError" | "passwordError" | "conflict" | "failed";

/**
 * What the profile step answers for a trimmed form; the first problem wins, in the order of the fields.
 * `kept` is the ship name the project already has: left as it is (and not empty or over 32) it stays valid,
 * because the server checks only a changed name, so continuing an older project is not stopped by the 2–32 rule.
 */
export function profileProblem(next: Profile, kept?: string): ProfileProblem | undefined {
  if (!next.name || next.name.length > 64) return "nameError";
  if (!/^[^@\s]+@[^@\s]+$/u.test(next.email)) return "emailError";
  if (next.password !== undefined && Array.from(next.password).length < 8) return "passwordError";
  const unchanged = kept !== undefined && next.ship === kept && next.ship !== "" && Array.from(kept).length <= MAX_LENGTH;
  if (!validName(next.ship) && !unchanged) return "shipError";
  return undefined;
}

/** A refused or failed save maps to a message; the typed values are never part of the answer. */
export function saveProblem(failure: unknown): ProfileProblem {
  const status = (failure as { status?: number } | null)?.status;
  return status === 409 ? "conflict" : status === 422 ? "emailError" : "failed";
}

const trimmed = (p: Profile): Profile => ({
  name: p.name.trim(),
  email: p.email.trim(),
  ship: p.ship.trim(),
  password: p.password,
});
const same = (a: Profile, b: Profile) =>
  a.name === b.name && a.email === b.email && a.ship === b.ship && a.password === b.password;

/**
 * The submit of the profile step as one decision. The trimmed values come back in every case, so the
 * form keeps what was typed and the person can press the button again. Values the host already saved
 * (`done`) are not sent a second time: coming back to the step and pressing Continue creates nothing twice.
 */
export async function submitProfile(
  data: Profile,
  save: (next: Profile) => Promise<void>,
  context: { kept?: string; done?: Profile } = {},
): Promise<{ next: Profile; problem?: ProfileProblem }> {
  const next = trimmed(data);
  const problem = profileProblem(next, context.kept);
  if (problem) return { next, problem };
  const { done } = context;
  if (done && same(done, next)) return { next };
  try {
    await save(next);
    return { next };
  } catch (failure) {
    return { next, problem: saveProblem(failure) };
  }
}

/** The wizard's draft: only the three typed fields. The step is not kept, it follows from the draft. */
const DRAFT_KEY = "welcome.draft";
export type DraftStore = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const blank = (p: Profile) => !p.name.trim() && !p.email.trim() && !p.ship.trim();

export function clearDraft(storage: DraftStore): void {
  try {
    storage.removeItem(DRAFT_KEY);
  } catch {
    // storage unavailable: there is no draft to remove
  }
}

/** Keeps name, email and ship and nothing else of what is passed; an empty form removes the draft. */
export function saveDraft(storage: DraftStore, form: Profile): void {
  if (blank(form)) return clearDraft(storage);
  try {
    storage.setItem(DRAFT_KEY, JSON.stringify({ name: form.name, email: form.email, ship: form.ship }));
  } catch {
    // storage full or blocked: the draft is lost, the wizard still works
  }
}

/** A typed form is kept as the draft, unless it is the form already saved: then nothing is left for another project in this tab. */
export function keepDraft(storage: DraftStore, form: Profile, saved?: Profile): void {
  const isSaved = !!saved && saved.name === form.name && saved.email === form.email && saved.ship === form.ship;
  if (isSaved) clearDraft(storage);
  else saveDraft(storage, form);
}

/** The draft as it was saved, or nothing when it is absent, unreadable or not three strings. */
export function readDraft(storage: DraftStore): Profile | undefined {
  try {
    const raw: unknown = JSON.parse(storage.getItem(DRAFT_KEY) ?? "null");
    if (!isRecord(raw)) return undefined;
    const { name, email, ship } = raw;
    if (typeof name !== "string" || typeof email !== "string" || typeof ship !== "string") return undefined;
    return { name, email, ship };
  } catch {
    return undefined;
  }
}

/** What the page remembers across a remount: the form the host already saved and the save under way. */
export type SavedMemory = {
  saved?: Profile | undefined;
  sending?: { form: Profile; answer: Promise<{ next: Profile; problem?: ProfileProblem }> } | undefined;
};

/**
 * Where the wizard opens and with what. The draft fills only what the profile leaves empty and opens the profile step,
 * unless the host asked for the connection. A profile that is already whole is the saved one.
 */
export function wizardStart(input: { profile: Profile; initialStep?: 1 | 2 | 3; draft?: Profile | undefined }): {
  step: 1 | 2 | 3;
  data: Profile;
  saved?: Profile;
} {
  const { profile, initialStep = 1, draft } = input;
  const data = {
    name: profile.name || draft?.name || "",
    email: profile.email || draft?.email || "",
    ship: profile.ship || draft?.ship || "",
    password: profile.email ? undefined : "",
  };
  const step = initialStep === 3 ? 3 : draft && !blank(draft) ? 2 : initialStep;
  const whole = profileProblem(profile, profile.ship) === undefined;
  return whole ? { step, data, saved: profile } : { step, data };
}

/**
 * The save of the profile step for one page: the same form is sent once, however fast or often it is confirmed,
 * and once it is saved it is not sent again by a wizard mounted later (the memory outlives the component).
 * A saved form removes the draft; a refused one keeps it.
 */
export function profileSaver(
  save: (next: Profile) => Promise<void>,
  context: { memory: SavedMemory; storage?: DraftStore | undefined; kept?: string | undefined },
): (data: Profile) => Promise<{ next: Profile; problem?: ProfileProblem }> {
  const { memory, storage, kept } = context;
  return (data) => {
    const form = trimmed(data);
    const sending = memory.sending;
    if (sending && same(sending.form, form)) return sending.answer;
    const answer = submitProfile(form, save, { kept, done: memory.saved }).then((result) => {
      if (!result.problem) {
        memory.saved = result.next;
        if (storage) clearDraft(storage);
      }
      if (memory.sending?.answer === answer) memory.sending = undefined;
      return result;
    });
    memory.sending = { form, answer };
    return answer;
  };
}

/** Closing the wizard (the button or Escape) forgets the draft and the page memory, then tells the host. */
export function leaveWizard(storage: DraftStore, onClose?: () => void, memory?: SavedMemory): void {
  clearDraft(storage);
  if (memory) {
    memory.saved = undefined;
    memory.sending = undefined;
  }
  onClose?.();
}
