type Texts = { saved: string; refused: string };

/** What the screen says after a write of the crew. Success is said only for a confirmed write (`true`), a refused or
 * failed one is said as not saved, and a host that answers nothing (pause, no write) is told nothing. An answer that
 * arrives after another screen was opened or a newer write started is dropped. `report` answers its caller the same way:
 * `true` or `false` for a write still on screen, else nothing. */
export function saveNotice(say: (text: string, refused?: boolean) => void) {
  let turn = 0;
  async function report(saving: unknown, texts: Texts): Promise<boolean | undefined> {
    const mine = (turn += 1);
    say("");
    const ok = await Promise.resolve(saving).catch(() => false);
    if (mine !== turn || typeof ok !== "boolean") return undefined;
    if (ok) say(texts.saved);
    else say(texts.refused, true);
    return ok;
  }
  return {
    clear() {
      turn += 1;
      say("");
    },
    report,
    /** Whether the write was kept, also when another screen was opened meanwhile: a move has to go on after it. */
    async follow(saving: unknown, texts: Texts) {
      void report(saving, texts);
      return (await Promise.resolve(saving).catch(() => false)) === true;
    },
  };
}
