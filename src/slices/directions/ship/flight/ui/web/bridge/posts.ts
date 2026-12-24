import { rooms } from "./plan";

/** Who stands in which room: member id → room id. */
export type Posts = Record<string, number>;

/** The posts stored in this browser; entries for rooms that no longer exist are dropped. */
export function readPosts(stored: unknown): Posts {
  if (!stored || typeof stored !== "object") return {};
  return Object.fromEntries(
    Object.entries(stored).filter(([, room]) => rooms.some((candidate) => candidate.id === room)),
  );
}

/** The posts after sending a member to a room, or (no room) releasing the member. */
export function withPost(posts: Posts, id: string, room?: number): Posts {
  const next = { ...posts };
  if (room) next[id] = room;
  else delete next[id];
  return next;
}
