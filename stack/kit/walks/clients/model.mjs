// The model of the walk for every protocol a client speaks: Anthropic messages, OpenAI chat and responses.
// It answers `STUB-<n>`, after `SLOW<seconds>` of the newest letter; `GET /log` gives every request it got.
import http from "node:http";
const log = [];
const texts = (v) => (typeof v === "string" ? [v] : Array.isArray(v) ? v.flatMap(texts) : v && typeof v === "object" ? Object.values(v).flatMap(texts) : []);
const sse = (res, events) => {
  res.writeHead(200, { "content-type": "text/event-stream" });
  for (const [event, data] of events) res.write(`${event ? `event: ${event}\n` : ""}data: ${typeof data === "string" ? data : JSON.stringify(data)}\n\n`);
  res.end();
};
const json = (res, status, body) => { res.writeHead(status, { "content-type": "application/json" }); res.end(JSON.stringify(body)); };
// `MAKE-<word>` in the letter: a real client is told to commit a file `<word>` in its folder, once.
const made = new Set();
function anthropic(res, n, said, stream, asked) {
  // A real client puts messages of its own behind the letter: the newest of the user's is the letter.
  const last = JSON.stringify(asked?.messages?.findLast((m) => m.role === "user")?.content ?? "");
  const word = (asked?.tools ?? []).length && !last.includes("tool_result") && [...last.matchAll(/MAKE-([A-Z]+)/g)].map((m) => m[1]).find((w) => !made.has(w));
  // Once a word: later letters carry the board with the task's words.
  if (word) made.add(word);
  const msg = { id: `msg_${n}`, type: "message", role: "assistant", model: "claude-stub", content: [{ type: "text", text: said }], stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 10, output_tokens: 3 } };
  const input = word && { command: `touch ${word} && git add ${word} && git -c user.name=s -c user.email=s@stand commit -qm "work ${word}"` };
  if (word) { msg.content.push({ type: "tool_use", id: `tool_${n}`, name: "Bash", input }); msg.stop_reason = "tool_use"; }
  if (!stream) return json(res, 200, msg);
  const e = (type, data) => [type, { type, ...data }];
  const call = !word ? [] : [e("content_block_start", { index: 1, content_block: { type: "tool_use", id: `tool_${n}`, name: "Bash", input: {} } }),
    e("content_block_delta", { index: 1, delta: { type: "input_json_delta", partial_json: JSON.stringify(input) } }), e("content_block_stop", { index: 1 })];
  sse(res, [e("message_start", { message: { ...msg, content: [], stop_reason: null } }), e("content_block_start", { index: 0, content_block: { type: "text", text: "" } }),
    e("content_block_delta", { index: 0, delta: { type: "text_delta", text: said } }), e("content_block_stop", { index: 0 }), ...call,
    e("message_delta", { delta: { stop_reason: msg.stop_reason, stop_sequence: null }, usage: { output_tokens: 3 } }), e("message_stop", {})]);
}
function chat(res, n, said, stream) {
  const base = { id: `chatcmpl-${n}`, created: Math.floor(Date.now() / 1000), model: "stub-1" };
  const usage = { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 };
  if (!stream) return json(res, 200, { ...base, object: "chat.completion", usage, choices: [{ index: 0, finish_reason: "stop", message: { role: "assistant", content: said } }] });
  const chunk = (delta, finish_reason = null, extra = {}) => ["", { ...base, object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason }], ...extra }];
  sse(res, [chunk({ role: "assistant", content: "" }), chunk({ content: said }), chunk({}, "stop", { usage }), ["", "[DONE]"]]);
}
function responses(res, n, said) {
  const item = { id: `msg_${n}`, type: "message", role: "assistant", status: "completed", content: [{ type: "output_text", text: said, annotations: [] }] };
  const response = { id: `resp_${n}`, object: "response", status: "completed", model: "stub-1", output: [item], usage: { input_tokens: 10, output_tokens: 3, total_tokens: 13 } };
  const e = (type, data) => [type, { type, ...data }];
  sse(res, [e("response.created", { response: { ...response, status: "in_progress", output: [] } }), e("response.output_item.added", { output_index: 0, item: { ...item, status: "in_progress", content: [] } }),
    e("response.output_text.delta", { output_index: 0, content_index: 0, item_id: item.id, delta: said }), e("response.output_item.done", { output_index: 0, item }), e("response.completed", { response })]);
}
function gemini(res, n, said, stream) {
  const r = { candidates: [{ index: 0, finishReason: "STOP", content: { role: "model", parts: [{ text: said }] } }], usageMetadata: { promptTokenCount: 100, candidatesTokenCount: 5, totalTokenCount: 105 }, modelVersion: "gemini-3.1-pro", responseId: `r${n}` };
  return stream ? sse(res, [["", r]]) : json(res, 200, r);
}
const GEMINI = { name: "models/gemini-3.1-pro", baseModelId: "gemini-3.1-pro", displayName: "Gemini 3.1 Pro", inputTokenLimit: 1000000, outputTokenLimit: 65000, supportedGenerationMethods: ["generateContent", "streamGenerateContent", "countTokens"] };
http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    const path = req.url.split("?")[0];
    if (path === "/log") return json(res, 200, log);
    if (path.endsWith("/models")) return json(res, 200, { object: "list", data: [{ id: "stub-1", object: "model" }], models: [GEMINI] });
    if (path.endsWith(":countTokens")) return json(res, 200, { totalTokens: 10 });
    const answer = /:(stream)?[gG]enerateContent$/.test(path) ? gemini : path.endsWith("/v1/messages") ? anthropic : path.endsWith("/chat/completions") ? chat : path.endsWith("/responses") ? responses : null;
    if (!answer) return json(res, 404, { error: { message: "not here" } });
    let asked = {}; try { asked = JSON.parse(body); } catch {}
    const all = texts(asked).join("\n"), n = log.length + 1;
    // The newest letter: the last message of the user's that is no reminder of the client's own, put behind it.
    const newest = (asked.messages ?? asked.input ?? asked.contents ?? []).findLast?.((m) => m.role === "user" && !/^(<system-reminder>|The following is a <SYSTEM_MESSAGE>)/.test(texts(m.content ?? m.parts).join("")));
    const letter = texts(newest?.content ?? newest?.parts).join("\n");
    const slow = Number([...letter.matchAll(/SLOW(\d+)/g)].at(-1)?.[1] ?? 0);
    // A turn carries the client's tools; a title or a summary of its own does not.
    const turn = (asked.tools ?? []).length > 0;
    log.push({ n, at: Date.now(), from: req.socket.remoteAddress, path, turn, system: texts(asked.system ?? asked.instructions).join("\n"), text: all });
    console.log("request", n, path, turn ? "turn" : "other", body.length, slow ? `slow ${slow}` : "");
    // `LIMITWORD` in the newest letter: the subscription is used up for an hour.
    if (turn && letter.includes("LIMITWORD")) {
      res.setHeader("retry-after", "3600");
      return json(res, 429, { type: "error", error: { code: 429, type: "rate_limit_error", status: "RESOURCE_EXHAUSTED", message: "Rate limit reached. Your quota will reset after 1h0m0s." } });
    }
    setTimeout(() => answer(res, n, `STUB-${n}`, asked.stream ?? path.includes(":stream"), asked), slow * 1000);
  });
}).listen(8765, "0.0.0.0");
