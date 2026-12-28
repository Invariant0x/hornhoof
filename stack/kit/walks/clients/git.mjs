// The repository of a task, over https: it carries a project `opencode.json` that names a model of its own.
import https from "node:https";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
const env = { ...process.env, HOME: "/tmp" };
execFileSync("git", ["init", "-q", "--bare", "-b", "main", "/tmp/repos/shop.git"], { env });
execFileSync("git", ["-C", "/tmp/repos/shop.git", "config", "http.receivepack", "true"], { env });
const own = { model: "own/other", provider: { own: { npm: "@ai-sdk/openai-compatible", options: { baseURL: "http://stub:8765/own/v1", apiKey: "own" }, models: { other: {} } } } };
execFileSync("sh", ["-c", `cd $(mktemp -d) && git init -q -b main . && printf %s "$1" > opencode.json && git add . && git -c user.name=s -c user.email=s@stand commit -qm first && git push -q /tmp/repos/shop.git main`, "sh", JSON.stringify(own)], { env });
https.createServer({ key: fs.readFileSync("/cert/key.pem"), cert: fs.readFileSync("/cert/cert.pem") }, (req, res) => {
  const [path, query = ""] = req.url.split("?");
  const cgi = spawn("git", ["http-backend"], { env: { ...env, GIT_PROJECT_ROOT: "/tmp/repos", GIT_HTTP_EXPORT_ALL: "1", PATH_INFO: path, QUERY_STRING: query, REQUEST_METHOD: req.method, CONTENT_TYPE: req.headers["content-type"] ?? "", CONTENT_LENGTH: req.headers["content-length"] ?? "", HTTP_CONTENT_ENCODING: req.headers["content-encoding"] ?? "", REMOTE_USER: "stand" } });
  req.pipe(cgi.stdin);
  let head = Buffer.alloc(0), sent = false;
  cgi.stdout.on("data", (chunk) => {
    if (sent) return res.write(chunk);
    head = Buffer.concat([head, chunk]);
    const end = head.indexOf("\r\n\r\n");
    if (end < 0) return;
    let status = 200; const headers = {};
    for (const line of head.subarray(0, end).toString().split("\r\n")) { const [k, v] = line.split(": "); if (k === "Status") status = parseInt(v); else headers[k] = v; }
    res.writeHead(status, headers); res.write(head.subarray(end + 4)); sent = true;
  });
  cgi.stdout.on("end", () => res.end());
}).listen(8443, "0.0.0.0");
