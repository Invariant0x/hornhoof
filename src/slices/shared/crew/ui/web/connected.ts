import type { Directory } from "@contract";
import { activeAccount } from "./staffing";

export function isConnectedAgent(directory: Directory, id: string): boolean {
  const member = directory.members.find((m) => m.id === id && m.kind === "agent");
  return Boolean(member && activeAccount(directory, member));
}
