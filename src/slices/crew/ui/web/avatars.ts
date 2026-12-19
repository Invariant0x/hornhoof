import type { Directory } from "@contract";

const names = [
  "Ada",
  "Aisha",
  "Alma",
  "Amara",
  "Ana",
  "Aya",
  "Bea",
  "Bianca",
  "Camila",
  "Carmen",
  "Dalia",
  "Dara",
  "Diana",
  "Eden",
  "Elena",
  "Ena",
  "Eva",
  "Farah",
  "Frida",
  "Grace",
  "Hana",
  "Ines",
  "Iris",
  "Jade",
  "Jana",
  "Joana",
  "June",
  "Kira",
  "Lara",
  "Laura",
  "Leyla",
  "Lia",
  "Liv",
  "Lola",
  "Luz",
  "Maia",
  "Mara",
  "Mei",
  "Mila",
  "Naomi",
  "Nina",
  "Noor",
  "Olga",
  "Pia",
  "Rina",
  "Rosa",
  "Sara",
  "Sofia",
  "Sora",
  "Tali",
  "Terra",
  "Uma",
  "Vera",
  "Viola",
  "Yara",
  "Yuki",
  "Zara",
  "Zoe",
  "Chiara",
  "Leila",
  "Abel",
  "Adam",
  "Alex",
  "Amir",
  "Andre",
  "Ari",
  "Ben",
  "Bruno",
  "Cesar",
  "Dante",
  "Diego",
  "Dorian",
  "Elias",
  "Felix",
  "Finn",
  "Gabriel",
  "Hugo",
  "Idris",
  "Ismail",
  "Jamal",
  "Jesse",
  "Kai",
  "Ken",
  "Luis",
  "Marco",
  "Mateo",
  "Max",
  "Nathan",
  "Noah",
  "Omar",
  "Oscar",
  "Pavel",
  "Rafael",
  "Raul",
  "Ren",
  "Sam",
  "Theo",
  "Victor",
  "Yuri",
  "Zane",
];
const atlases = import.meta.glob<string>("./assets/portraits/crew-*.png", {
  eager: true,
  query: "?url",
  import: "default",
});
export function avatarFor(avatar?: number) {
  if (avatar === undefined || !Number.isInteger(avatar) || avatar < 0 || avatar >= 100) return;
  const image = atlases["./assets/portraits/crew-" + Math.floor(avatar / 25) + ".png"];
  if (!image) return;
  return { image, position: (avatar % 5) * 25 + "% " + (Math.floor(avatar / 5) % 5) * 25 + "%" };
}
export function female(avatar: number) {
  return (Math.floor(avatar / 5) % 5) % 2 === 0;
}
export function candidate(team: Directory) {
  const used = new Set(team.members.map((m) => m.avatar));
  const labels = new Set(team.members.map((m) => m.name.trim().normalize("NFKC").toLowerCase()));
  const portraits = Array.from({ length: 100 }, (_, i) => i);
  const recent = portraits.filter((id) => !used.has(id));
  const random = (list: number[]) => list[Math.floor(Math.random() * list.length)]!;
  const avatar = random(recent.length ? recent : portraits);
  const pool = names.slice(female(avatar) ? 0 : 60, female(avatar) ? 60 : 100);
  const available = pool.filter((name) => !labels.has(name.toLowerCase()));
  const chosen = available.length ? available : pool;
  const base = chosen[Math.floor(Math.random() * chosen.length)]!;
  let name = base;
  for (let i = 2; labels.has(name.toLowerCase()); i++) name = base + " " + i;
  return { avatar, name };
}
