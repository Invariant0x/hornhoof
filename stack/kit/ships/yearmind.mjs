// What a stand-in agent of the year's ship answers when its turn is taken as an open page takes it.
const WORDS = "coffee beans roast batch order delivery page payment store packing client letter date layout check budget review supplier grind taste".split(" ");
const pick = (all) => all[Math.floor(Math.random() * all.length)];
const chance = (p) => Math.random() < p;
export const prose = (length) => { let text = ""; while (text.length < length) text += `${pick(WORDS)}${chance(0.12) ? "." : ""} `; return text.slice(0, length).trim() + "."; };
// Mostly a line or two, sometimes a page, rarely much more.
const answer = () => { const r = Math.random(); return prose(r < 0.6 ? 20 + Math.random() * 120 : r < 0.9 ? 200 + Math.random() * 900 : r < 0.99 ? 1500 + Math.random() * 3000 : 9000 + Math.random() * 5000); };
const block = (value) => "\n```json\n" + JSON.stringify(value) + "\n```";
const hop = (text) => Math.max(0, ...[...text.matchAll(/\[h=(\d+)\]/g)].map((m) => +m[1]));
let serial = 0;

export function kindOf(text) {
  if (/Do the task in your copy/.test(text)) return "work";
  if (/A result of your team/.test(text)) return "result";
  if (/No task is waiting in the queue/.test(text)) return "board";
  if (/The task ".*is waiting\./.test(text)) return "stopped";
  if (/A moment of your own/.test(text)) return "moment";
  if (/ asks you privately\./.test(text)) return "asked";
  if (/This is the answer of /.test(text)) return "answered";
  if (/L#\d+/.test(text)) return "letter";
  if (/Colleagues in this chat|Public crew lounge/.test(text)) return "group";
  return "other";
}

/** The board's answer: twelve tasks for the agents whose turns are taken here. */
function board(text) {
  const owners = [...text.matchAll(/^- (a\d\d) «/gm)].map((m) => m[1]).filter((id) => id === "a00" || id > "a04");
  const goals = [...text.matchAll(/^- (g\d+) «/gm)].map((m) => m[1]);
  if (!owners.length || !goals.length) return "Nothing to add.";
  const add = Array.from({ length: 12 }, () => ({ goalId: pick(goals), title: `${prose(30)} ${++serial}`, detail: prose(50 + Math.random() * 600), acceptanceCriteria: prose(60), ownerIds: [pick(owners)] }));
  return "New tasks." + block({ action: "tasks", add, change: [], goals: [] });
}

export function reply(kind, text) {
  const chain = hop(text);
  // A question goes at most three colleagues deep: what goes further is the ship's own doing.
  const ask = () => block({ action: "direct", to: `Agent a${String(5 + Math.floor(Math.random() * 15)).padStart(2, "0")}`, text: `Q#${++serial} [h=${chain + 1}] ${prose(30 + Math.random() * 400)}` });
  if (kind === "board") return board(text);
  if (kind === "result") {
    const id = /Task (\S+): /.exec(text)?.[1];
    return id ? "Accepted." + block({ action: "tasks", change: [{ id, status: "done" }], add: [], goals: [] }) : answer();
  }
  if (kind === "stopped") {
    const id = /\(([^()\s]+)\) is waiting/.exec(text)?.[1];
    return "Dropped." + block({ action: "tasks", change: [{ id, status: "cancelled" }], add: [], goals: [] });
  }
  if (kind === "moment") return "OK";
  if (kind === "asked") return `${answer()} ${/Q#\d+/.exec(text)?.[0] ?? ""} [h=${chain}]`;
  if (kind === "letter" && chance(0.12) && chain < 3) return answer() + ask();
  return answer();
}
