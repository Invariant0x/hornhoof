// A person in a browser: `node page.mjs PLAYWRIGHT_DIR URL OUT`. A PDF and a link to the officer, the plan, a yes in
// words, and the performer's letter names the file.
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import path from "node:path";

const [playwright, url, out] = process.argv.slice(2);
const { chromium } = createRequire(path.join(playwright, "x"))("playwright");
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
await page.addInitScript(() => localStorage.setItem("hornhoof.locale.v2", "en"));
const wait = (ms) => page.waitForTimeout(ms);
const js = (expression) => page.evaluate(expression).catch(() => undefined);
const press = (text) => js(`(()=>{const t=${JSON.stringify(text)}; const b=[...document.querySelectorAll("button,summary,a,[role=button],[role=tab]")].find(b=>b.getClientRects().length&&(b.getAttribute("aria-label")===t||b.textContent.trim()===t||b.getAttribute("title")===t)); b?.click(); return !!b})()`);
let failed = false;
const point = (name, ok) => { console.log(ok ? "PASS" : "FAIL", name); failed ||= !ok; };
const until = async (check, seconds) => { for (let i = 0; i < seconds; i++) { if (await check()) return true; await wait(1000); } return false; };
// What the letters of an agent's turns named, as the model of the walks noted it.
const given = (agent) => execFileSync("docker", ["exec", "walk-ship", "node", "--input-type=module", "-e", `import("/stand/talk.mjs").then((t) => console.log(JSON.stringify(t.given("${agent}"))))`], { encoding: "utf8" });
// The officer of the stand does what a letter tells it: these are its two decisions.
const show = "call show_plan " + JSON.stringify({ title: "Brief summary", result: "A summary is ready", branches: [{ title: "Summary", reason: "The brief is to be retold", tasks: [{ title: "Retell the brief", detail: "PLAN-TASK: retell the brief and the page https://example.org/brief", role: "Developer" }] }] });
const start = "call start_plan {}";
// The field of the talk, where the file lies: the bridge has one of its own.
const field = `[...document.querySelectorAll("textarea")].find(t=>t.parentElement.querySelector("input[type=file]"))`;
const say = async (words) => {
  // The value is set and the button clicked from the page itself: the plan's window lies over the composer and lets no
  // pointer or keyboard through to it.
  await js(`(()=>{const t=${field}; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,"value").set.call(t,${JSON.stringify(words)}); t.dispatchEvent(new Event("input",{bubbles:true}))})()`);
  await wait(500);
  // The send button of this composer; a letter that left empties the field.
  await until(() => js(`(()=>{const t=${field}; if(!t.value) return true; t.parentElement.querySelector("button[aria-label=Send]")?.click(); return false})()`), 30);
};

await page.goto(url);
await wait(6000);
await js(`(()=>{const i=document.querySelector('input[aria-label="Ship name"],input[placeholder="Ship name"]'); if(!i)return; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(i,"Stand"); i.dispatchEvent(new Event("input",{bubbles:true}))})()`);
await wait(500); await press("Finish setup"); await wait(3000); await press("Skip"); await wait(3000);
await press("Communications"); await wait(3000);
const file = page.locator("input[type=file]").first();
point("the officer's chat takes a file", (await file.count()) === 1);
await file.setInputFiles({ name: "brief.pdf", mimeType: "application/pdf", buffer: Buffer.from("%PDF-1.4\nbrief\n%%EOF\n") });
await wait(4000);
await say(show);
point("the officer got the letter", await until(() => given("mira").includes("show_plan"), 90));
const plan = () => js(`fetch("/api/shared/plan-start/shown?with=mira",{headers:{"x-hornhoof":"bridge"}}).then(r=>r.json()).then(s=>s.plans.length>0)`);
point("the plan is shown", await until(plan, 90));
// The plan is a card to read: its words are in the talk, and nothing on it is pressed.
let card;
await until(async () => (card = await js(`(()=>{const at=[...document.querySelectorAll("h2")].find(h=>h.textContent==="Brief summary")?.closest("div")?.parentElement; return at?{task:at.innerText.includes("Retell the brief"),pressed:at.querySelectorAll("button,input,select").length}:null})()`)), 30);
point("the plan is a card with its task and nothing to press", card?.task === true && card.pressed === 0);
await page.screenshot({ path: path.join(out, "plan-card.png") });
await say(start);
const record = () => js(`fetch("/api/project",{headers:{"x-hornhoof":"bridge"}}).then(r=>r.json()).then(v=>JSON.stringify(v.records?.["shared/assignments"]?.value??{}))`);
const started = Date.now();
point("the task and its performer are on the board", await until(async () => /Retell the brief.*?"ownerIds":\["lev"\]|"ownerIds":\["lev"\].*?Retell the brief/.test(await record()), 60));
console.log("the board after", Math.round((Date.now() - started) / 1000), "s:", (await record())?.slice(0, 700));
point("the started plan is closed", await until(async () => !(await plan()), 30));
await say(start);
await wait(10000);
point("a second yes makes no second task", ((await record()).match(/"title":"Retell the brief"/g) ?? []).length === 1);
const clock = () => js(`/[0-9]{2}:[0-9]{2}:[0-9]{2}/.exec(document.body.innerText)?.[0]`);
const get = (route) => js(`fetch("${route}",{headers:{"x-hornhoof":"bridge"}}).then(r=>r.json()).then(v=>JSON.stringify(v.records?.["shared/goals"]?.value??v).slice(0,600))`);
// The clock is watched for 20 s with the plan's window as it stands, then, if it has not moved, closed. Everything seen
// is printed, so a red point says whether the page, the window or the ship held it.
const watch = async (state) => {
  const seen = [];
  const moved = await until(async () => { seen.push(await clock()); return new Set(seen.filter((at) => at && at !== "00:00:00")).size > 1; }, 20);
  console.log("clock", state, JSON.stringify(seen), "windows", await js(`[...document.querySelectorAll("dialog[open]")].map(d=>d.innerText.split("\\n")[0]).join(", ")`), "\ncontrol", await get("/api/shared/control"), "\ngoal", await get("/api/project"));
  return moved;
};
await press("Bridge"); await wait(3000);
let runs = await watch("as it stands");
if (!runs) { await press("Close"); runs = await watch("window closed"); }
point("the clock runs", runs);
point("the performer got the task of the plan", await until(() => given("lev").includes("Retell the brief"), 180));
point("its letter names the file", await until(() => given("lev").includes("brief.pdf"), 30));
if (failed) { await page.screenshot({ path: path.join(out, "plan.png") }); console.log((await js("document.body.innerText"))?.replaceAll("\n", " | ").slice(0, 2000)); }
await browser.close();
process.exit(failed ? 1 : 0);
