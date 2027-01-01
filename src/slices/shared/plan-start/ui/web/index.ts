import { useEffect, useState } from "react";
import { api, keepSame, pollVisible } from "#api";

/** The plan the first officer showed the captain and nobody has started yet; `id` is its letter. */
export async function shownPlan(officerId: string, signal?: AbortSignal) {
  const { plans } = await api<{ plans: { letter: string; block: string }[] }>(`/api/shared/plan-start/shown?with=${encodeURIComponent(officerId)}`, { signal });
  const card = plans[0];
  return card && { id: card.letter, block: card.block };
}

export function useShownPlan(officerId: string | undefined, captain: boolean) {
  const [plan, setPlan] = useState<Awaited<ReturnType<typeof shownPlan>>>();
  useEffect(() => {
    setPlan(undefined);
    if (!captain || !officerId) return;
    // A read that failed leaves what was read before.
    return pollVisible(10_000, (signal) => shownPlan(officerId, signal).then((next) => setPlan(keepSame<typeof plan>(next)), () => {}));
  }, [officerId, captain]);
  return plan;
}
