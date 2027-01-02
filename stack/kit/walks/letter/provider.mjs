// The provider of the walk: `POST /v1/messages`, answered as a stream. Given the index of a letter, it reads it,
// looks for the mail function and writes the answer through `aicore-tool`, one command a request; else it says "Done.".
import http from "node:http";

export const ANSWER = "Answer of the walk, kettle-7481.";
const quote = (value) => "'" + JSON.stringify(value).replaceAll("'", `'\\''`) + "'";
const texts = (message) => typeof message.content === "string" ? [message.content] : message.content.flatMap((b) =>
  b.type === "text" ? [b.text] : b.type === "tool_result" ? texts(b) : []);

// The calls made for each index. A line typed while a turn runs is merged into that turn's history, so the place
// of a result says nothing about which letter it is for.
const made = new Map();

// The next command of this turn, or nothing when its letters are answered. A letter that comes during the turn is typed
// into it, so the turn may have several: the first one not answered is next.
function next(messages) {
  // What a command printed may name an index too: only the typed line begins a turn.
  const said = messages.map((m) => texts({ content: typeof m.content === "string" ? m.content : m.content.filter((b) => b.type === "text") }).join("\n"));
  const over = said.findLastIndex((t, i) => messages[i].role === "assistant" && t === "Done.");
  const typed = said.flatMap((t, i) => (i > over && messages[i].role === "user" ? t.match(/[^\s'"]+index\.jsonl/g) ?? [] : []));
  for (const path of new Set(typed)) {
    const command = step(path, messages);
    if (command) return { path, command };
  }
}

function step(path, messages) {
  const ids = made.get(path) ?? made.set(path, []).get(path);
  const results = messages.flatMap((m) => Array.isArray(m.content) ? m.content : [])
    .filter((b) => b.type === "tool_result" && ids.includes(b.tool_use_id)).map((b) => texts(b).join("\n"));
  if (results.length === 0) return `cat '${path}'`;
  if (results.length === 1) return `printf '%s' ${quote({ query: "mail" })} | aicore-tool search`;
  if (results.length > 2) return;
  // The ship's own letters may lie in the same index: the answer goes to the person.
  const letters = results[0].split("\n").filter((l) => l.startsWith("{")).map((l) => JSON.parse(l));
  const letter = letters.findLast((l) => l.metadata?.kind === "person");
  if (!letter) return;
  const revision = Number(results[1].match(/"revision"\s*:\s*(\d+)/)?.[1] ?? 1);
  // A walk of several letters reads which one is answered; "CARGO" asks for a file of the agent's to be handed in.
  const text = process.env.ECHO ? `${ANSWER} ${letter.text}` : ANSWER;
  const args = { outgoing_id: "walk-" + letter.letter_id, text, files: [], reply_ref: letter.reply_ref, reply_to: [letter.letter_id] };
  const steps = [{ call_id: "walk-" + letter.letter_id, name: "mail.write", args }];
  const cargo = letter.text.includes("CARGO");
  if (cargo) steps.unshift({ call_id: "cargo-" + letter.letter_id, name: "hand_in_file", args: { path: "cargo.txt" } });
  const file = cargo ? "echo cargo-3052 > cargo.txt; " : "";
  return `${file}printf '%s' ${quote({ revision, steps })} | aicore-tool execute`;
}

// Its own prefix: one started again does not repeat the ids of the history.
let calls = 0;
const run = Date.now().toString(36);
http.createServer(async (req, res) => {
  let raw = "";
  for await (const chunk of req) raw += chunk;
  if (req.method !== "POST") return res.writeHead(req.method === "HEAD" ? 200 : 404).end();
  const body = JSON.parse(raw || "{}");
  if (req.url.includes("count_tokens")) return res.end('{"input_tokens":10}');
  const { path, command } = (body.tools?.length ? next(body.messages ?? []) : undefined) ?? {};
  // "SLOW" keeps the turn open for a minute by the model itself: a command that runs this long is put in the background by
  // the program when another letter comes, and the turn goes on without it.
  if (command?.includes("SLOW")) await new Promise((done) => setTimeout(done, 60_000));
  const id = command && `toolu_${run}_${++calls}`;
  if (command) made.get(path).push(id);
  console.log(req.url, body.model, body.tools?.length ?? 0, command ?? "");
  const block = command
    ? { start: { type: "tool_use", id, name: "Bash", input: {} }, delta: { type: "input_json_delta", partial_json: JSON.stringify({ command, description: "step" }) } }
    : { start: { type: "text", text: "" }, delta: { type: "text_delta", text: "Done." } };
  const stop = command ? "tool_use" : "end_turn";
  const message = { id: "msg_walk", type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 10, output_tokens: 1 } };
  if (!body.stream) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ ...message, content: [{ type: "text", text: "Done." }], stop_reason: "end_turn" }));
  }
  res.writeHead(200, { "content-type": "text/event-stream" });
  for (const event of [
    { type: "message_start", message },
    { type: "content_block_start", index: 0, content_block: block.start },
    { type: "content_block_delta", index: 0, delta: block.delta },
    { type: "content_block_stop", index: 0 },
    { type: "message_delta", delta: { stop_reason: stop, stop_sequence: null }, usage: { output_tokens: 5 } },
    { type: "message_stop" },
  ]) res.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
  res.end();
}).listen(9911, "127.0.0.1");
