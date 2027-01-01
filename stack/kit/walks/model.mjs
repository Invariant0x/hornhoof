// The model behind the agents of the walks, on port 8765 of each computer's own container: a local-model sign-in in the form
// of OpenAI, the only client of the walks that needs no sign-in of a provider. Everything else is the real core. A
// turn reads the index its typed line names and notes it in `/data/given.jsonl`; a person's letter `call <function>
// <json>` is done through `aicore-tool` and what came is the answer; any other letter of a person is answered
// `done: <text>`, one that ends in ` long` only when /tmp/enough is there.
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import http from "node:http";

const quote = (value) => "'" + JSON.stringify(value).replaceAll("'", `'\\''`) + "'";
const tool = (command, body) => `printf '%s' ${quote(body)} | aicore-tool ${command}`;
const words = (content) => typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join("\n");
const INDEX = /index '([^']+\/index\.jsonl)'/;

// The next command of the turn that began with the newest typed line, or nothing when it is over.
async function next(messages) {
  const start = messages.findLastIndex((m) => m.role === "user" && INDEX.test(words(m.content)));
  if (start < 0) return;
  const path = words(messages[start].content).match(INDEX)[1];
  const results = messages.slice(start + 1).filter((m) => m.role === "tool").map((m) => words(m.content));
  // A key carried to another computer keeps its model here: the index of an agent there is read by that agent.
  const far = !existsSync(path);
  if (far && !results.length) return `cat '${path}'`;
  const index = far ? results.shift() : readFileSync(path, "utf8");
  const letters = index.split("\n").filter((line) => line.startsWith("{")).map((line) => JSON.parse(line));
  if (!results.length) appendFileSync("/data/given.jsonl", JSON.stringify({ path, letters }) + "\n");
  const letter = letters.findLast((l) => l.metadata?.kind === "person");
  if (!letter) return;
  const [, name, input] = letter.text.match(/^call (\S+) (.*)$/s) ?? [];
  const shell = letter.text.match(/^sh (.*)$/s)?.[1];
  // The revision of the list of functions comes first, then the function of the letter, then the answer.
  const revision = Number(results[shell ? 1 : 0]?.match(/"revision"\s*:\s*(\d+)/)?.[1] ?? 0);
  const execute = (at, call, args) => tool("execute", { revision, steps: [{ call_id: `walk-${at}-${letter.letter_id}`, name: call, args }] });
  const turn = [
    ...(shell ? [() => shell] : []),
    () => tool("search", { query: name ?? "mail" }),
    ...(name ? [() => execute("call", name, JSON.parse(input))] : []),
    async () => {
      if (letter.text.endsWith(" long")) while (!existsSync("/tmp/enough")) await new Promise((done) => setTimeout(done, 500));
      const text = shell ? results[0] : name ? results.at(-1) : "done: " + letter.text;
      return execute("answer", "mail.write", { outgoing_id: "walk-" + letter.letter_id, text, files: [], reply_ref: letter.reply_ref, reply_to: [letter.letter_id] });
    },
  ];
  return turn[results.length]?.();
}

http.createServer(async (req, res) => {
  if (req.url.endsWith("/models")) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ object: "list", data: [{ id: "stub-1", object: "model" }] }));
  }
  if (!req.url.endsWith("/chat/completions")) return res.writeHead(404).end();
  let raw = "";
  for await (const chunk of req) raw += chunk;
  const asked = JSON.parse(raw);
  const command = asked.tools?.length ? await next(asked.messages) : undefined;
  // How many typed turns the client still holds: more than one is one talk kept.
  const held = asked.messages.filter((m) => m.role === "user" && INDEX.test(words(m.content))).length;
  console.log(asked.model, asked.tools?.length ?? 0, "turns", held, command?.slice(0, 200) ?? "");
  const message = command
    ? { role: "assistant", tool_calls: [{ index: 0, id: "call_" + Date.now(), type: "function", function: { name: "bash", arguments: JSON.stringify({ command, description: "step", timeout: 600000 }) } }] }
    : { role: "assistant", content: "Done." };
  const finish = command ? "tool_calls" : "stop";
  const head = { id: "walk", created: 0, model: asked.model };
  // The check of a sign-in asks for no stream.
  if (!asked.stream) {
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ ...head, object: "chat.completion", choices: [{ index: 0, message, finish_reason: finish }] }));
  }
  res.writeHead(200, { "content-type": "text/event-stream" });
  for (const choice of [{ index: 0, delta: message, finish_reason: null }, { index: 0, delta: {}, finish_reason: finish }])
    res.write(`data: ${JSON.stringify({ ...head, object: "chat.completion.chunk", choices: [choice] })}\n\n`);
  res.end("data: [DONE]\n\n");
}).listen(8765, "0.0.0.0");
