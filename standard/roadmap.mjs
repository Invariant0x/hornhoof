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

export function writeMap(root, out) {
  const roadmap = readFileSync(join(root, "decisions/ROADMAP.md"), "utf8");
  const featuresMd = criteriaFromFeaturesMd(readFileSync(join(root, "decisions/FEATURES.md"), "utf8"));
  const numbers = [0, 0, 0],
    states = ["Готово", "Частично", "В плане"];
  let body = "";
  const groups = roadmap.split(/^## (?=\d+\.)/m).slice(1);
  for (const part of groups) {
    const [label] = part.split("\n");
    const rows = part.split("\n").flatMap((line) => {
      const token = line.match(/^- \[(x| )\] \[([FIP]\d+)\]\([^)]+\) (.*)$/);
      if (!token) return [];
      const [, check, code, text] = token;
      const state = check === "x" ? 0 : text.includes("**частично**") ? 1 : 2;
      const paused = state !== 0 && text.includes("**на паузе**");
      numbers[state]++;
      let title = text;
      let note = "";
      if (state === 0) {
        const struck = text.match(/^~~([\s\S]+?)~~(?:\s+—\s+([\s\S]+))?$/);
        if (struck) {
          title = struck[1];
          note = struck[2] ?? "";
        } else {
          const sep = text.indexOf(" — ");
          if (sep !== -1) {
            title = text.slice(0, sep);
            note = text.slice(sep + 3);
          }
        }
      } else {
        const meta = text.match(
          /^([\s\S]+?)\s+—\s+(?:\*\*(?:частично|на паузе)\*\*(?:\s*(?:,|·|—|\()\s*\*\*(?:частично|на паузе)\*\*\)?)?)(?:\s*[.:—–-]\s*|\s+)?([\s\S]*)$/,
        );
        if (meta) {
          title = meta[1];
          note = meta[2] ?? "";
        } else if (paused) {
          title = text.replace(/\s*\(\*\*на паузе\*\*\)\s*/g, " ").replace(/\s*\*\*на паузе\*\*\s*/g, " ").trim();
        }
      }
      const facts = code.startsWith("F") ? (featuresMd.get(code) ?? []) : [];
      const badge = paused ? ' <em class="pause">На паузе</em>' : "";
      const caption =
        "<b>" + code + "</b><span>" + plain(title) + badge + "</span><small>" + states[state] + "</small>";
      if (!facts.length && !note)
        return ['<div class="task nofold" data-s="' + state + '">' + caption + "</div>"];
      return [
        '<details data-s="' +
          state +
          '" class="task"><summary>' +
          caption +
          '</summary><div class="more">' +
          (note ? "<p>" + plain(note) + "</p>" : "") +
          (facts.length ? "<ul>" + facts.map((f) => "<li>" + plain(f) + "</li>").join("") + "</ul>" : "") +
          "</div></details>",
      ];
    });
    body += "<section><h2>" + plain(label) + "</h2>" + rows.join("") + "</section>";
  }
  const count = numbers.reduce((a, b) => a + b, 0);
  const filters = ["Все", ...states]
    .map(
      (f, i) =>
        '<button aria-pressed="' +
        (i === 0) +
        '" data-filter="' +
        (i - 1) +
        '">' +
        f +
        " <b>" +
        (i ? numbers[i - 1] : count) +
        "</b></button>",
    )
    .join("");
  const fonts = ["Onest", "Tektur"]
    .map(
      (f) =>
        "@font-face{font-family:" +
        f +
        ";src:url(data:font/woff2;base64," +
        readFileSync(join(root, "src/platform/web/fonts/" + f + ".woff2")).toString(
          "base64",
        ) +
        ")}",
    )
    .join("");
  writeFileSync(
    join(out, "Карта проекта.html"),
    `<!doctype html><html lang="ru"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
  <title>Hornhoof · Карта проекта</title><style>${fonts}
  *{box-sizing:border-box}[hidden]{display:none!important}body{margin:0 auto;padding:28px 24px 45px;max-width:1110px;background:#081320;color:#e4eefb;font:450 16px/1.55 Onest,sans-serif}h1,h2{font:560 29px/1.2 Tektur}h2{font-size:20px;margin:30px 0 13px}
  header,nav{display:flex;align-items:center;gap:12px;flex-wrap:wrap}header{justify-content:space-between}a{color:#92dcff;text-decoration:none}p{color:#aeccdd;margin:6px 0 15px}
  nav{position:sticky;top:0;background:#081320fa;padding:12px 0;z-index:1}button,input{font:inherit;color:inherit;background:#11263a;border:1px solid #254257;min-height:42px;padding:7px 12px;border-radius:4px}input{flex:auto;min-width:0}button{cursor:pointer}button b{margin-left:6px;color:#a4c7dc}button[aria-pressed=true]{border-color:#83ddf1;color:#b9efff}summary,.nofold{display:grid;grid-template-columns:55px 1fr auto;gap:10px;align-items:center;padding:13px 17px;cursor:pointer}.nofold{cursor:default}.task{background:#0f2031;margin-bottom:3px;border-left:2px solid #30495d}.task:hover{background:#142a3e}.task b{font:540 14px Tektur;color:#a1bacc}.task small{font-size:13px;color:#96aebe}.task[data-s="0"]{border-color:#71dfbb}.task[data-s="0"] span{text-decoration:line-through;color:#98b5bd}.task[data-s="0"] small{color:#71dfbb}.task[data-s="1"]{border-color:#6fbce5}.task[data-s="1"] small{color:#a1e3ff}
  .more{padding:2px 33px 14px 82px;font-size:14px}ul{padding-left:18px}li{margin:6px 0;color:#c5d7e3}.more p{color:#a5e0fd}summary::-webkit-details-marker{display:none}.pause{display:inline-block;margin-left:8px;padding:1px 7px;border:1px solid #8a6d3b;border-radius:999px;background:#2b2316;color:#f1cf8a;font:500 12px/1.4 Onest,sans-serif;font-style:normal;text-decoration:none;vertical-align:middle;white-space:nowrap}
  @media(max-width:620px){body{padding:12px;font-size:14px}nav{gap:5px}button{font-size:12px;padding:5px 8px}input{width:100%}h1{font-size:24px}summary,.nofold{grid-template-columns:38px 1fr auto;gap:5px;padding:12px 9px}.task small{font-size:11px}.pause{margin-left:5px;padding:1px 6px;font-size:11px}.more{padding:0 14px 14px 51px}}
  </style>
  <header><h1>Hornhoof · Карта проекта</h1><a href="Мостик.html">Открыть мостик ↗</a></header>
  <p>Версия 0.3.3 · Статус «Готово» означает приёмку в сборке и не гарантирует установку. Подписки, устройства и цели открываются в установленном проекте. «Мостик» показывает 3D автономно. Нажмите на пункт, чтобы увидеть примечание и критерии готовности.</p>
  <nav>${filters}<input type="search" placeholder="Найти по названию или ID" aria-label="Поиск"></nav>
  <main>${body}</main><script>
   let chosen="-1";const input=document.querySelector("input"),buttons=[...document.querySelectorAll("button")];
   function update(){for(const button of buttons)button.setAttribute("aria-pressed",button.dataset.filter===chosen);for(const section of document.querySelectorAll("section")){let n=0;for(const row of section.querySelectorAll(".task")){row.hidden=(chosen!="-1"&&chosen!==row.dataset.s)||!row.textContent.toLowerCase().includes(input.value.toLowerCase().trim());if(!row.hidden)n++}section.hidden=n===0}}
   for(const b of buttons)b.onclick=()=>{chosen=b.dataset.filter;update()};input.oninput=update;
  </script></html>`,
  );
}
