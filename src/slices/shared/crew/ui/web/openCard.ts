import { useEffect, useLayoutEffect, useRef } from "react";
import type { Directory } from "@contract";

/** "Back" returns the list to where it stood when a card opened: a narrow screen hides the list meanwhile. */
export function useListReturn(listing: boolean) {
  const list = useRef<HTMLDivElement>(null);
  const saved = useRef<number>(undefined);
  useLayoutEffect(() => {
    if (!listing || saved.current === undefined || !list.current) return;
    list.current.scrollTop = saved.current;
    saved.current = undefined;
  }, [listing]);
  // Only a visible list has a place to keep.
  return { list, remember: () => void (listing && (saved.current = list.current?.scrollTop)) };
}

/** The member whose card a screen shows: only the members tab's card and its editor. */
export const cardOf = (tab: string, screen: string, id?: string) =>
  tab === "members" && (screen === "detail" || screen === "edit") ? id || undefined : undefined;

/** The host's address is the source on entry, reload and back/forward: the panel follows a change of the member whose
 * card should be open (`wanted`), once that member is in the directory. */
export function useFollowAddress(
  wanted: string | undefined,
  open: string | undefined,
  directory: Directory | undefined,
  show: (id: string | undefined) => void,
) {
  useEffect(() => {
    if (!directory || (wanted || undefined) === open) return;
    if (wanted && !directory.members.some((m) => m.id === wanted)) return;
    show(wanted || undefined);
  }, [wanted, directory]);
}
