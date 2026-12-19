import type { Directory } from "@contract";
import { read, save } from "#storage";
import { restoredCrew } from "./staffing";

/** The crew directory the client remembers, repaired by the crew rules. */
export function savedTeam(): Directory {
  return restoredCrew(read("directory") as Directory | null);
}

/** Saves the crew: to the project when there is one, else into this browser's memory. */
export function saveTeam(
  server: { put(key: "workspace/crew", value: Directory): Promise<boolean> } | undefined,
  data: Directory,
): void {
  if (server) void server.put("workspace/crew", data);
  else save("directory", data);
}
