import { useCallback, useEffect, useState } from "react";
import { createGroup, listGroups, type GroupDraft } from "../../slices/shared/inbox/ui/web";

type Group = Readonly<{ name: string; members: readonly string[] }>;

/**
 * The groups of the Communications centre: the user's departments, read for any signed-in user through the inbox
 * slice's client, once, again when somebody joins or leaves (`aboard`) and on `reread` (the server gives each only the groups of their membership; being the captain is not asked), and
 * the one open in the centre (first the address's). Until the list comes the groups are not known
 * (`ids` undefined: an address of a group waits for them); without a user there are none. A list that fails to come
 * stays unknown and is asked for again, so a passing failure never takes the user off a group's address.
 */
export function useCentreGroups(on: boolean, startId: string | undefined, aboard: string) {
  const [list, setList] = useState<Readonly<Record<string, Group>>>();
  const [id, open] = useState(startId);
  const [turn, setTurn] = useState(0);
  const reread = useCallback(() => setTurn((n) => n + 1), []);
  useEffect(() => {
    if (!on) return;
    let alive = true;
    let again: number | undefined;
    listGroups().then(
      (groups) => {
        if (alive) setList(groups);
      },
      () => {
        if (alive) again = window.setTimeout(reread, 5000);
      },
    );
    return () => {
      alive = false;
      clearTimeout(again);
    };
  }, [on, turn, aboard, reread]);
  const ids = on ? list && Object.keys(list) : [];
  async function create(draft: GroupDraft) {
    const group = await createGroup(draft);
    setList((previous) => ({ ...previous, [group.id]: { name: group.name, members: group.members } }));
    return group.id;
  }
  return { list: on ? list : undefined, ids, id, open, reread, create: on ? create : undefined };
}
