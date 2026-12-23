import { fetchCopy } from "../../slices/shared/task-copies/ui/web";

/** F91: ask for the version only. The server prepares the reviewer's packet after checking access. */
export async function taskHead(taskId: string): Promise<string | undefined> {
  try {
    return (await fetchCopy(taskId))?.status?.head || undefined;
  } catch {
    return undefined;
  }
}
