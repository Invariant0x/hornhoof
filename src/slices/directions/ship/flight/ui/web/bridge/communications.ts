import type { Receipt } from "@contract";
export type Contact = {
  name: string;
  role: string;
  subscription: string;
  online: boolean;
  kind?: "human" | "agent";
  task?: string;
  image?: string;
  position?: string;
  avatar?: number;
  providerMark?: string;
  gender?: "male" | "female";
  department?: string;
  room?: string;
  status?: string;
};
export function isHumanContact(id: string, contact?: Contact): boolean {
  if (contact?.kind === "human") return true;
  if (contact?.kind === "agent") return false;
  return id === "captain";
}
export type Transcript = Array<{ who: "me" | "mira"; body: string; id?: string; receipt?: Receipt; at?: number }>;
