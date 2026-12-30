import type { Directory } from "@contract";
import names from "../../contract/names.json";

const atlases = import.meta.glob<string>("./assets/portraits/crew-*.webp", {
  eager: true,
  query: "?url",
  import: "default",
});
export function avatarFor(avatar?: number) {
  if (avatar === undefined || !Number.isInteger(avatar) || avatar < 0 || avatar >= 100) return;
  const image = atlases["./assets/portraits/crew-" + Math.floor(avatar / 25) + ".webp"];
  if (!image) return;
  return { image, position: (avatar % 5) * 25 + "% " + (Math.floor(avatar / 5) % 5) * 25 + "%" };
}
export function female(avatar: number) {
  return (Math.floor(avatar / 5) % 5) % 2 === 0;
}
export function candidate(team: Directory) {
  const taken = [...team.members, ...(team.hiring ?? []).map((hire) => hire.person)];
  const used = new Set(taken.map((m) => m.avatar));
  const labels = new Set(taken.map((m) => m.name.trim().normalize("NFKC").toLowerCase()));
  const portraits = Array.from({ length: 100 }, (_, i) => i);
  const recent = portraits.filter((id) => !used.has(id));
  const random = (list: number[]) => list[Math.floor(Math.random() * list.length)]!;
  // Ivan is among the first five agents, every place as likely: the next one hired is he with 1/(5 - n).
  const agents = taken.filter((m) => m.kind === "agent").length;
  const ivan = agents < 5 && !labels.has("ivan") && Math.random() * (5 - agents) < 1;
  const free = recent.length ? recent : portraits;
  const avatar = random(ivan ? free.filter((id) => !female(id)) : free);
  if (ivan) return { avatar, name: "Ivan" };
  const pool = names.slice(female(avatar) ? 0 : 60, female(avatar) ? 60 : 100);
  const available = pool.filter((name) => !labels.has(name.toLowerCase()));
  const chosen = available.length ? available : pool;
  const base = chosen[Math.floor(Math.random() * chosen.length)]!;
  let name = base;
  for (let i = 2; labels.has(name.toLowerCase()); i++) name = base + " " + i;
  return { avatar, name };
}
