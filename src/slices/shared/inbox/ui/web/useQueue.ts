import { useEffect, useState } from "react";
import { unreadBox, type Letters } from "./box";

/** What a member has not read, asked again when `revision` changes; null before the first read and with no box. */
export function useQueue(memberId: string | undefined, revision?: string): Letters | null {
  const [queue, setQueue] = useState<Letters | null>(null);
  useEffect(() => {
    let active = true;
    setQueue(null);
    if (memberId) void unreadBox(memberId).then((page) => active && setQueue(page), () => { /* Never invent what cannot be read. */ });
    return () => {
      active = false;
    };
  }, [memberId, revision]);
  return queue;
}
