#!/usr/local/bin/node
// A CLI that only stays: what the ship starts it with is what is looked at. It says it is signed in.
const said = process.argv.slice(2).join(" ");
if (said === "auth status --json") { console.log(JSON.stringify({ loggedIn: true, authMethod: "claude.ai" })); process.exit(0); }
if (said === "login --status") process.exit(0);
if (said === "login status") { console.log("Logged in using ChatGPT"); process.exit(0); }
if (process.argv.includes("--version")) { console.log("9.9.9 (stand-in)"); process.exit(0); }
process.stdout.write("\x1b[?2004hstand-in\r\n");
process.stdin.resume();
setInterval(() => {}, 1000);
