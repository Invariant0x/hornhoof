// The year's ship in a person's browser: how long the page takes to open with the whole history and how it
// scrolls. Usage: node browser.mjs PLAYWRIGHT_DIR; the address is in SHIPS_IO/address.
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";

const { chromium } = createRequire(path.join(process.argv[2], "x"))("playwright");
const io = process.env.SHIPS_IO;
const address = fs.readFileSync(path.join(io, "address"), "utf8");
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const errors = [];
page.on("pageerror", (error) => errors.push(String(error).slice(0, 200)));
// What scrolls on the page, the same for measuring, scrolling and reading back.
await page.addInitScript(() => {
  window.scrolling = () => [...document.querySelectorAll("*")].filter((e) => e.scrollHeight > e.clientHeight + 100 && /auto|scroll/.test(getComputedStyle(e).overflowY));
});
const start = Date.now();
await page.goto(address, { waitUntil: "load", timeout: 60_000 });
// The crew is drawn on a canvas: the goal's line under it says the page has its data.
await page.getByText("Sell our coffee online").first().waitFor({ timeout: 60_000 }).catch(() => errors.push("the goal never showed"));
const result = { openMs: Date.now() - start };

/** What scrolls, how tall the tallest is and how much is drawn. */
const measure = () => page.evaluate(() => {
  const boxes = window.scrolling();
  return { boxes: boxes.length, tallest: Math.max(0, ...boxes.map((e) => e.scrollHeight)), nodes: document.querySelectorAll("*").length, textKB: Math.round(document.body.innerText.length / 1024) };
});

/** Scrolls everything that scrolls from end to end; the longest frame is what a person feels. */
const scroll = () => page.evaluate(async () => {
  const boxes = window.scrolling();
  let worst = 0, total = 0, frames = 0, last = performance.now();
  const frame = () => new Promise((done) => requestAnimationFrame((now) => { const took = now - last; worst = Math.max(worst, took); total += took; frames++; last = now; done(); }));
  await frame();
  worst = 0; total = 0; frames = 0;
  for (const box of boxes) for (let i = 0; i <= 40; i++) { box.scrollTop = (box.scrollHeight * (40 - i)) / 40; await frame(); }
  return { worstFrameMs: Math.round(worst), meanFrameMs: frames ? Math.round(total / frames) : 0 };
});

/** To the top, and every earlier page asked for, until the talk grows no more. */
async function wholeHistory() {
  let pages = 0, before = -1;
  for (; pages < 200; pages++) {
    await page.evaluate(() => { for (const e of window.scrolling()) e.scrollTop = 0; });
    const earlier = page.getByRole("button", { name: /previous|earlier|older|show more|load more/i }).first();
    if (await earlier.isVisible().catch(() => false)) await earlier.click().catch(() => {});
    await page.waitForTimeout(700);
    const { tallest, textKB } = await measure();
    const now = tallest * 1000 + textKB;
    if (now === before) break;
    before = now;
  }
  return pages;
}

result.main = { ...(await measure()), ...(await scroll()) };
await page.screenshot({ path: path.join(io, "main.png") });
// The Communications centre, then the talk with one of the tab agents.
for (const [name, at] of [["centre", "chat"], ["talk", "chat/a05"]]) {
  const opened = Date.now();
  await page.goto(new URL(at, `${address}/`).href, { waitUntil: "load", timeout: 60_000 }).catch((error) => errors.push(String(error).slice(0, 200)));
  await page.getByText("Agent a05").first().waitFor({ timeout: 30_000 }).catch(() => errors.push(`${name}: Agent a05 never showed`));
  const openMs = Date.now() - opened;
  await page.waitForTimeout(2000);
  const earlierPages = await wholeHistory();
  result[name] = { openMs, earlierPages, ...(await measure()), ...(await scroll()) };
  await page.screenshot({ path: path.join(io, `${name}.png`) });
}
result.errors = errors.slice(0, 10);
fs.writeFileSync(path.join(io, "browser.json"), JSON.stringify(result, null, 1));
console.log(JSON.stringify(result));
await browser.close();
