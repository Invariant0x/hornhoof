#!/usr/bin/env node
// Everything the walk puts around the launcher, by the last word: the stand-in of `app-server access` (run by
// the stand-in `docker` of a Mac or Windows, or mounted as /app/app-server in a real container), the answer in
// place of the window, and a command with a child of its own.
const net = require("node:net");
const { spawn } = require("node:child_process");

const word = process.argv.at(-1);
if (word === "wanted") {
  console.log('{"ask":"en"}');
} else if (word === "serve") {
  const line = net.connect(Number(process.env.HH_WALK_PORT), "127.0.0.1");
  process.stdin.pipe(line);
  line.pipe(process.stdout);
  line.on("error", () => process.exit(1));
  line.on("close", () => process.exit(0));
} else if (word === "ask") {
  process.exit(Number(process.env.HH_ANSWER || 0));
} else if (word === "tree") {
  // The child leaves the command's group where there is one.
  const child = spawn(process.execPath, [__filename, "sleep"], { stdio: "ignore", detached: process.platform !== "win32" });
  console.log(`pids ${process.pid} ${child.pid}`);
  setInterval(() => {}, 1000);
} else if (word === "sleep") {
  setInterval(() => {}, 1000);
} else {
  process.exit(2);
}
