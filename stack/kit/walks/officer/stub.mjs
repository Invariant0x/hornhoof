// The model of the stand (OpenAI Chat Completions). A letter about the board is answered with what /next holds,
// any work letter with "Done."; a result of the team in words, or with "done" after /accept; /log tells what was asked.
import http from "node:http";
const boards = [], works = [], results = [];
let accept = false;
let next = "Nothing to add.";
const text = (c) => (typeof c === "string" ? c : (c ?? []).map((p) => p.text ?? "").join("\n"));
let n = 0;
http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    let json = {}; try { json = JSON.parse(body || "{}"); } catch {}
    const send = (code, type, out) => { res.writeHead(code, { "content-type": type }); res.end(out); };
    if (req.url === "/log") return send(200, "application/json", JSON.stringify({ boards, works, results }));
    if (req.url === "/accept") { accept = true; return send(200, "application/json", "{}"); }
    if (req.url === "/next") { next = json.reply; return send(200, "application/json", "{}"); }
    if (req.url.endsWith("/models")) return send(200, "application/json", JSON.stringify({ object: "list", data: [{ id: "stub-1", object: "model" }] }));
    const last = (json.messages ?? []).at(-1), said = text(last?.content);
    let reply = "OK";
    // Requests without tools are the runtime's own (titles), not a turn.
    if ((json.tools ?? []).length && last?.role === "user") {
      if (said.includes("A result of your team")) {
        results.push(said);
        const task = /Task ([^:\s]+):/.exec(said)?.[1];
        reply = accept ? JSON.stringify({ action: "tasks", change: [{ id: task, status: "done" }] }) : "I will look.";
      } else if (said.includes("No task is waiting in the queue")) { boards.push(said); reply = next; }
      else if (said.includes("Stand task")) { works.push(said); reply = "Done."; }
    }
    const id = ++n, base = { id: `chatcmpl-${id}`, created: Math.floor(Date.now() / 1000), model: "stub-1" };
    const usage = { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 };
    if (!json.stream) return send(200, "application/json", JSON.stringify({ ...base, object: "chat.completion", usage, choices: [{ index: 0, finish_reason: "stop", message: { role: "assistant", content: reply } }] }));
    res.writeHead(200, { "content-type": "text/event-stream" });
    const chunk = (delta, finish_reason = null, extra = {}) => res.write(`data: ${JSON.stringify({ ...base, object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason }], ...extra })}\n\n`);
    chunk({ role: "assistant", content: "" });
    chunk({ content: reply });
    chunk({}, "stop", { usage });
    res.end("data: [DONE]\n\n");
  });
}).listen(8765, "0.0.0.0");
