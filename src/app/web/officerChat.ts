import { useEffect, useState } from "react";
import type { Directory } from "@contract";
import { api, keepSame, pollVisible } from "#api";
import { chatLines, talk, type ChatLine } from "../../slices/shared/inbox/ui/web";

export type { ChatLine };

/** A crew member's saved direct chat, for both Bridge and Communications centre (also while the agent is offline). */
export async function loadChatOf(id: string, directory: Directory, signedIn: boolean): Promise<ChatLine[]> {
  if (!signedIn || !directory.members.some((m) => m.id === id && m.kind === "agent" && !m.excluded)) return [];
  return chatLines((await talk(id)).letters, id);
}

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
