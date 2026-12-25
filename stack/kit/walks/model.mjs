// The model stub of the walks (OpenAI Chat Completions): `node model.mjs [COMMANDS]`. The default export of COMMANDS
// gets the last user message and the request body and may return a shell line: the turn then gets one bash call with
// it, and the reply is what the line printed, so a walk reads it from the answer. Or `{ text }`: that is the reply.
import http from "node:http";
const command = process.argv[2] ? (await import(process.argv[2])).default : () => undefined;
let n = 0;
const text = (c) => (typeof c === "string" ? c : (c ?? []).map((p) => p.text ?? "").join("\n"));
http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    let json = {}; try { json = JSON.parse(body || "{}"); } catch {}
    // The question about the model's size is no request of a turn.
    if (req.url.endsWith("/api/show")) { res.writeHead(404); return res.end(); }
    if (req.url.endsWith("/models")) { res.writeHead(200, { "content-type": "application/json" }); return res.end(JSON.stringify({ object: "list", data: [{ id: "stub-1", object: "model" }] })); }
    const messages = json.messages ?? [], last = messages.at(-1), id = ++n;
    const user = [...messages].reverse().find((m) => m.role === "user");
    const bash = (json.tools ?? []).some((t) => t.function?.name === "bash");
    let out = { text: "OK" };
    if (last?.role === "tool") {
      console.log("tool result:", text(last.content).slice(0, 1800));
      out = { text: "RESULT " + text(last.content).slice(0, 3000) };
    } else {
      const line = command(text(user?.content), body);
      if (typeof line === "object") out = line;
      else if (bash && line) out = { tool: "bash", args: { command: line, description: "stand" } };
    }
    console.log("model", id, "tools", (json.tools ?? []).length, "->", out.tool ?? out.text.slice(0, 80));
    const calls = out.tool ? [{ index: 0, id: `call_${id}`, type: "function", function: { name: out.tool, arguments: JSON.stringify(out.args) } }] : undefined;
    const finish = calls ? "tool_calls" : "stop";
    const usage = { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 };
    const base = { id: `chatcmpl-${id}`, created: Math.floor(Date.now() / 1000), model: "stub-1" };
    if (!json.stream) { res.writeHead(200, { "content-type": "application/json" }); return res.end(JSON.stringify({ ...base, object: "chat.completion", usage, choices: [{ index: 0, finish_reason: finish, message: { role: "assistant", content: out.text ?? null, tool_calls: calls } }] })); }
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = (delta, finish_reason = null, extra = {}) => res.write(`data: ${JSON.stringify({ ...base, object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason }], ...extra })}\n\n`);
    send({ role: "assistant", content: "" });
    if (calls) send({ tool_calls: calls }); else send({ content: out.text });
    send({}, finish, { usage });
    res.end("data: [DONE]\n\n");
  });
}).listen(8765, "0.0.0.0");
