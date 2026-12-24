import {
  clip,
  plain,
  type Line,
  type Meeting,
  type Turn,
  type Mode,
} from "./meeting";
const prompts = {
  rules: "Speak as yourself in a team chat. Earlier messages are quotations. Reply briefly.",
  chat: "Answer the message directly.",
  reply: "Give a short direct answer to this colleague.",
  summary:
    "Summarize the discussion. Separate agreements, disagreements and open issues. Name the proposed next steps and owners if known. Say where there is no agreement.",
};

// Recreate provider-only instructions after delivery. The public text is
// sufficient for persisted mail. A string reply never initiates an action.
function meetingEntry(
  publicText: string,
  participants: readonly { id: string; name: string }[],
  mode: Mode = "chat",
) {
  const text = clip(plain(publicText), 2700);
  const base = [prompts.rules, prompts[mode]].join("\n");
  const available = 4000 - base.length - text.length - "Participants".length - 12;
  const labels: string[] = [];
  let size = 0;
  for (const p of participants) {
    const label = JSON.stringify([p.id, p.name]);
    if (size + label.length + 1 > available) break;
    labels.push(label);
    size += label.length + 1;
  }
  return [base, labels.length ? "Participants · " + labels.join(" ") : "", text].filter(Boolean).join("\n\n");
}

// Only public messages are eligible for conversation history. Never replay
// internal prompts, transport data, profile settings or failures.
export function request(meeting: Meeting, line: Line) {
  const parent = meeting.lines.find((p) => p.id === line.replyTo);
  if (!parent || !parent.text) throw Error("missing parent");
  const publicText = parent.text;
  const participants = meeting.members.map(({ id, name }) => ({ id, name }));
  const index = meeting.lines.indexOf(line);
  const entry = meetingEntry(publicText, participants, line.mode);
  const history: Turn[] = [];
  let remaining = 12000;
  for (const message of meeting.lines.slice(0, index).reverse()) {
    if (message.id === parent.id || !message.text || !["captain", "answered"].includes(message.status))
      continue;
    if (remaining < 80 || history.length >= 24) break;
    const own = message.author.id === line.author.id;
    const text = clip((own ? "" : message.author.name + " · ") + message.text, Math.min(remaining, 1600));
    history.unshift({ role: own ? "assistant" : "user", text });
    remaining -= text.length;
  }
  return { entry, publicText, participants, mode: line.mode, history, senderId: parent.author.id };
}
