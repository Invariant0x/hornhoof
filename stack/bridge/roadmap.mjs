import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const escape = (value) => value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
const plain = (value) => escape(value.replaceAll("~~", "").replaceAll("**", "").replaceAll("`", ""));

function criteriaFromFeaturesMd(markdown) {
  const map = new Map();
  let current = null;
  for (const raw of markdown.split(/\r?\n/)) {
    const heading = raw.match(/^### (F\d+)\s*·/);
    if (heading) {
      current = heading[1];
      map.set(current, []);
      continue;
    }
    if (!current) continue;
    if (/^(?:##\s|###\s|<a\s+id)/i.test(raw)) {
      current = null;
      continue;
    }
    const item = raw.match(/^- (.+)$/);
    if (item) map.get(current).push(item[1].trim());
  }
  return map;
}

// Accept legacy section labels as input. Write all navigation in English.
function normaliseRoadmap(markdown) {
  return markdown
    .replace(/^(## \d+\. )\u0420\u0430\u0431\u043e\u0442\u0430(?= · )/gm, "$1Work")
    .replace(/^(## \d+\. )\u041f\u043b\u0430\u0442\u0444\u043e\u0440\u043c\u0430(?= · )/gm, "$1Platform")
    .replace(/^(## \d+\. )\u0418\u0433\u0440\u0430(?= · )/gm, "$1Game")
    .replace(/\*\*(?:\u0447\u0430\u0441\u0442\u0438\u0447\u043d\u043e|partial)\*\*/gi, "**partial**")
    .replace(/\*\*(?:\u043d\u0430 \u043f\u0430\u0443\u0437\u0435|paused)\*\*/gi, "**paused**");
}

const states = ["Done", "Partial", "Planned"];

function taskContents(text, state) {
  if (state === 0) {
    const accepted = text.match(/^~~(.+?)~~(?:\s+—\s+(.+))?$/);
    if (accepted) return [accepted[1], accepted[2]];
    const sep = text.indexOf(" — ");
    return sep < 0 ? [text] : [text.slice(0, sep), text.slice(sep + 3)];
  }
  const parts = text.match(
    /^(.+?)\s+—\s+\*\*(?:partial|paused)\*\*(?:\s*(?:,|·|—|\()\s*\*\*(?:partial|paused)\*\*\)?)?(?:\s*[.:—–-]\s*|\s+)?(.*)$/,
  );
  if (parts) return [parts[1], parts[2]];
  return [text.replace(/\s*\(?\*\*paused\*\*\)?\s*/g, " ").trim()];
}

function taskRow(code, state, text, facts = []) {
  const [title, note] = taskContents(text, state);
  const paused = state !== 0 && text.includes("**paused**");
  const badge = paused ? ' <em class="pause">Paused</em>' : "";
  const caption = `<b>${code}</b><span>${plain(title)}${badge}</span><small>${states[state]}</small>`;
  if (!facts.length && !note) return `<div class="task nofold" data-s="${state}">${caption}</div>`;
  const description = note ? `<p>${plain(note)}</p>` : "";
  const criteria = facts.length ? "<ul>" + facts.map((f) => "<li>" + plain(f) + "</li>").join("") + "</ul>" : "";
  return `<details data-s="${state}" class="task"><summary>${caption}</summary><div class="more">${description}${criteria}</div></details>`;
}

function groupedTasks(roadmap, featuresMd) {
  const domains = { product: [0, 0, 0], game: [0, 0, 0] };
  const seen = new Set();
  const groups = roadmap.split(/^## (?=\d+\.)/m).slice(1);
  const sections = groups.map((part) => {
    const [label, ...lines] = part.split("\n");
    const area = label.match(/^\d+\. (Work|Platform|Game) · /)?.[1];
    if (!area) throw new Error("Unknown roadmap group " + label);
    const domain = area === "Game" ? "game" : "product";
    const rows = [];
    for (const line of lines) {
      if (!line.startsWith("- [")) continue;
      const token = line.match(/^- \[(x| )\] \[([FIP]\d+)\]\([^)]+\) (.*)$/);
      if (!token) throw new Error("Malformed roadmap item " + line);
      const [, check, code, text] = token;
      if (seen.has(code)) throw new Error("Duplicate roadmap item " + code);
      seen.add(code);
      const state = check === "x" ? 0 : text.includes("**partial**") ? 1 : 2;
      domains[domain][state]++;
      rows.push(taskRow(code, state, text, featuresMd.get(code)));
    }
    return `<section data-domain="${domain}"><h2>${plain(label)}</h2>${rows.join("")}</section>`;
  });
  const numbers = domains.product.map((n, i) => n + domains.game[i]);
  return { domains, numbers, body: sections.join("") };
}

export function writeMap(root, out) {
  const roadmap = normaliseRoadmap(readFileSync(join(root, "decisions/ROADMAP.md"), "utf8"));
  const featuresMd = criteriaFromFeaturesMd(readFileSync(join(root, "decisions/FEATURES.md"), "utf8"));
  const { domains, numbers, body } = groupedTasks(roadmap, featuresMd);
  const count = numbers.reduce((a, b) => a + b, 0);
  const link = roadmap.match(/\(http:\/\/127\.0\.0\.1:(\d{1,5})\/\)/);
  const entry = link ? `<a href="http://127.0.0.1:${link[1]}/">Open Hornhoof ↗</a>` : "";
  const filters = ["All", ...states].map((word, i) => {
    const n = i ? numbers[i - 1] : count;
    return `<button aria-pressed="${i === 0}" data-filter="${i - 1}">${word} <b>${n}</b></button>`;
  }).join("");
  const fonts = ["Onest", "Tektur"].map((name) => {
    const bytes = readFileSync(join(root, "src/platform/web/fonts/" + name + ".woff2"));
    return `@font-face{font-family:${name};src:url(data:font/woff2;base64,${bytes.toString("base64")})}`;
  }).join("");
  writeFileSync(
    join(out, "roadmap.html"),
    `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
  <title>Hornhoof · Roadmap</title><style>${fonts}
  *{box-sizing:border-box}[hidden]{display:none!important}body{margin:0 auto;padding:28px 24px 45px;max-width:1110px;background:#081320;color:#e4eefb;font:450 16px/1.55 Onest,sans-serif}h1,h2{font:560 29px/1.2 Tektur}h2{font-size:20px;margin:30px 0 13px}
  header,nav{display:flex;align-items:center;gap:12px;flex-wrap:wrap}header{justify-content:space-between}a{color:#92dcff;text-decoration:none}p{color:#aeccdd;margin:6px 0 15px}
  nav{position:sticky;top:0;background:#081320fa;padding:12px 0;z-index:1}button,input{font:inherit;color:inherit;background:#11263a;border:1px solid #254257;min-height:42px;padding:7px 12px;border-radius:4px}input{flex:auto;min-width:0}button{cursor:pointer}button b{margin-left:6px;color:#a4c7dc}button[aria-pressed=true]{border-color:#83ddf1;color:#b9efff}summary,.nofold{display:grid;grid-template-columns:55px 1fr auto;gap:10px;align-items:center;padding:13px 17px;cursor:pointer}.nofold{cursor:default}.task{background:#0f2031;margin-bottom:3px;border-left:2px solid #30495d}.task:hover{background:#142a3e}.task b{font:540 14px Tektur;color:#a1bacc}.task small{font-size:13px;color:#96aebe}.task[data-s="0"]{border-color:#71dfbb}.task[data-s="0"] span{text-decoration:line-through;color:#98b5bd}.task[data-s="0"] small{color:#71dfbb}.task[data-s="1"]{border-color:#6fbce5}.task[data-s="1"] small{color:#a1e3ff}
  .more{padding:2px 33px 14px 82px;font-size:14px}ul{padding-left:18px}li{margin:6px 0;color:#c5d7e3}.more p{color:#a5e0fd}summary::-webkit-details-marker{display:none}.pause{display:inline-block;margin-left:8px;padding:1px 7px;border:1px solid #8a6d3b;border-radius:999px;background:#2b2316;color:#f1cf8a;font:500 12px/1.4 Onest,sans-serif;font-style:normal;text-decoration:none;vertical-align:middle;white-space:nowrap}
  @media(max-width:620px){body{padding:12px;font-size:14px}nav{gap:5px}button{font-size:12px;padding:5px 8px}input{width:100%}h1{font-size:24px}summary,.nofold{grid-template-columns:38px 1fr auto;gap:5px;padding:12px 9px}.task small{font-size:11px}.pause{margin-left:5px;padding:1px 6px;font-size:11px}.more{padding:0 14px 14px 51px}}
  .scope{display:flex;gap:8px;flex-wrap:wrap;margin:14px 0 9px}.scope button{display:flex;flex:1 1 245px;align-items:center;justify-content:space-between;gap:6px;padding:10px 13px}.scope strong{font-weight:550;font-variant-numeric:tabular-nums}
  </style>
  <header><h1>Hornhoof · Roadmap</h1>${entry}</header>
  <div class="scope" aria-label="Areas">
    <button data-area="product" aria-pressed="false">Work and platform <strong>${domains.product[0]} of ${domains.product.reduce((a,b)=>a+b)}</strong></button>
    <button data-area="game" aria-pressed="false">Game <strong>${domains.game[0]} of ${domains.game.reduce((a,b)=>a+b)}</strong></button>
  </div>
  <p>Accepted ${numbers[0]} of ${count}. Remaining ${count - numbers[0]}. Filter by area or status. Expand an item to read its acceptance criteria.</p>
  <nav>${filters}<input type="search" placeholder="Find by title or ID" aria-label="Search"></nav>
  <main>${body}</main><script>
   const input=document.querySelector("input");
   const statusButtons=document.querySelectorAll("[data-filter]");
   const areas=document.querySelectorAll("[data-area]");
   let area="",chosen="-1";
   function update(){
     const stats=[0,0,0],query=input.value.toLowerCase().trim();
     for(const b of areas)b.setAttribute("aria-pressed",b.dataset.area===area);
     for(const section of document.querySelectorAll("section")){
       const visible=!area||area===section.dataset.domain;
       let n=0;
       for(const row of section.querySelectorAll(".task")){
         if(visible)stats[row.dataset.s]++;
         row.hidden=!visible||(chosen!="-1"&&chosen!==row.dataset.s)||!row.textContent.toLowerCase().includes(query);
         if(!row.hidden)n++;
       }
       section.hidden=n===0;
     }
     for(const b of statusButtons){
       const i=Number(b.dataset.filter);
       b.setAttribute("aria-pressed",b.dataset.filter===chosen);
       b.querySelector("b").textContent=i<0?stats.reduce((a,b)=>a+b):stats[i];
     }
   }
   for(const b of statusButtons)b.onclick=()=>{chosen=b.dataset.filter;update()};
   for(const b of areas)b.onclick=()=>{area=area===b.dataset.area?"":b.dataset.area;update()};
   input.oninput=update;
  </script></html>`,
  );
}
