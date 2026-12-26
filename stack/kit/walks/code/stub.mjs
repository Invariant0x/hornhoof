// Each mark is one bash line in the copy of the task; a letter with a result of the team is accepted. Beside the
// model, a repository over https whose password is the walk's made-up key.
import https from "node:https";
import fs from "node:fs";
import { spawn, execFileSync } from "node:child_process";
const commit = (word) => `echo ${word} > ${word}.txt; git add ${word}.txt && git -c user.name=dev -c user.email=dev@stand commit -qm "work ${word}"; echo "COMMIT exit $?"`;
const commands = {
  "MAKE-ONE": `echo "HOST $(hostname)"; echo "BEFORE $(git rev-list --count HEAD) $(ls | tr '\\n' ' ')"; ${commit("one")}`,
  "MAKE-TWO": commit("two"),
  "MAKE-THREE": `${commit("three")}; sleep 40`,
  "MAKE-FOUR": `ls; ${commit("four")}`,
  "MAKE-FIVE": commit("five"),
};
const bare = "/tmp/repos/shop.git";
const env = { PATH: "/usr/bin:/bin", HOME: "/tmp" };
execFileSync("git", ["init", "-q", "--bare", "-b", "main", bare], { env });
execFileSync("git", ["-C", bare, "config", "http.receivepack", "true"], { env });
execFileSync("sh", ["-c", `d=$(mktemp -d) && cd $d && git init -q -b main . && echo old > old.txt && git add . && git -c user.name=s -c user.email=s@stand commit -qm first && echo readme > README.md && git add . && git -c user.name=s -c user.email=s@stand commit -qm second && git push -q ${bare} main`], { env });
const basic = "Basic " + Buffer.from("stand:" + process.env.KEY).toString("base64");
https.createServer({ key: fs.readFileSync("/cert/key.pem"), cert: fs.readFileSync("/cert/cert.pem") }, (req, res) => {
  const [path, query = ""] = req.url.split("?");
  const allowed = req.headers.authorization === basic;
  console.log("git", req.method, path, allowed ? "key accepted" : "no key");
  if (!allowed) { res.writeHead(401, { "www-authenticate": 'Basic realm="stand"' }); return res.end(); }
  const cgi = spawn("git", ["http-backend"], { env: { ...env, GIT_PROJECT_ROOT: "/tmp/repos", GIT_HTTP_EXPORT_ALL: "1", PATH_INFO: path, QUERY_STRING: query, REQUEST_METHOD: req.method, CONTENT_TYPE: req.headers["content-type"] ?? "", HTTP_CONTENT_ENCODING: req.headers["content-encoding"] ?? "", GIT_PROTOCOL: req.headers["git-protocol"] ?? "", REMOTE_USER: "stand" } });
  req.pipe(cgi.stdin);
  let head = Buffer.alloc(0), sent = false;
  cgi.stdout.on("data", (d) => {
    if (sent) return res.write(d);
    head = Buffer.concat([head, d]);
    const at = head.indexOf("\r\n\r\n");
    if (at < 0) return;
    let status = 200; const headers = {};
    for (const line of head.subarray(0, at).toString().split("\r\n")) { const [k, v] = line.split(": "); if (k === "Status") status = parseInt(v); else headers[k] = v; }
    res.writeHead(status, headers); res.write(head.subarray(at + 4)); sent = true;
  });
  cgi.stdout.on("end", () => res.end());
}).listen(8443, "0.0.0.0");
export default (said) => {
  const result = /A result of your team[\s\S]*?Task ([^:\s]+):/.exec(said);
  if (result) {
    console.log("result letter about", result[1]);
    return { text: JSON.stringify({ action: "tasks", change: [{ id: result[1], status: "done" }] }) };
  }
  // The latest mark: a letter may quote the earlier ones.
  const [at, mark] = Object.keys(commands).map((m) => [said.lastIndexOf(m), m]).sort((a, b) => b[0] - a[0])[0];
  return at < 0 ? undefined : commands[mark];
};
