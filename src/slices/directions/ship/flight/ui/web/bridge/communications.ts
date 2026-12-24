import { rooms } from "./plan";
import type { Receipt } from "@contract";
import type { Instruction } from "./targeting";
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
const aliases: Record<number, RegExp> = {
  1: /пилот|рубк[ауи]|кабин/,
  2: /навигац|штурм/,
  3: /совет|командн.{0,7}зал/,
  4: /анализ|аналит/,
  5: /торгов|сделк/,
  6: /риск/,
  7: /радио|связь/,
  8: /развед/,
  9: /вычисл|сервер/,
  10: /жилой|спальн|койк/,
  11: /кухн|камбуз/,
  12: /кают.комп|столов/,
  13: /оранжер|растен|теплиц|сад/,
  14: /лаборатор/,
  15: /медблок|медиц/,
  16: /крио/,
  17: /машинн|двигател|реактор/,
  18: /энерго/,
  19: /мастерск/,
  20: /склад/,
  21: /кладов|холодиль/,
  22: /наружн.{0,5}шлюз/,
  23: /стыковоч|док\b/,
  24: /галере/,
  25: /кают/,
  26: /обзор/,
};
export function request(text: string): Instruction | undefined {
  const t = text.trim().toLocaleLowerCase("ru").replaceAll("ё", "е");
  if (/шлюз|за борт|в космос/.test(t)) return { type: "airlock" };
  if (/отдохни|отдыхай|сделай перерыв|ложись спать/.test(t)) return { type: "rest" };
  if (/снять назначение|на вахту|к работе|по графику|по расписанию|продолжай|работай$/.test(t))
    return { type: "resume" };
  if (!/отвеча|займи|иди |перейди|направля|назнач|закреп|встань|дежур|работа[йе]|переходи/.test(t)) return;
  const code = t.match(/(?:№|отсек\S*\s+|^)(\d{1,2})(?!\d)/u);
  const roomId = code
    ? Number(code[1])
    : (rooms.find((r) => t.includes(r.name.toLowerCase()))?.id ??
      rooms.find((r) => aliases[r.id]?.test(t))?.id);
  if (roomId) return { type: "post", roomId };
}
