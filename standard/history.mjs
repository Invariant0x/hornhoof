#!/usr/bin/env node
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { PROJECT_FILE, loadRules, readProject } from "./canon/rules.mjs";

// The history of a project: decisions, runs and their artifacts, kept as plain files. The index is derived from them and
// rebuilt from nothing every time; who may see which record is data of the project (access.json). Every rule that is a
// list (statuses, fields, folders, codes) comes from the history section of standard/canon/rules.json.

const sha = (data) => createHash("sha256").update(data).digest("hex");
const asList = (value) => (Array.isArray(value) ? value : value === undefined || value === "" ? [] : [value]);

/** `---` header of `key: value` lines; a value is a text, `[a, b]`, `{k: v}` or `key:` followed by `- item` lines. */
export function parseRecord(text) {
  const match = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(text);
  if (!match) return { error: "нет заголовка между строками ---" };
  const fields = {};
  const lines = match[1].split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (!line.trim()) continue;
    const pair = /^([A-Za-z_][\w-]*):\s*(.*)$/.exec(line);
    if (!pair) return { error: `строка заголовка не вида «ключ: значение»: ${line.slice(0, 60)}` };
    const [, key, raw] = pair;
    if (key in fields) return { error: `ключ ${key} повторён` };
    const value = raw.trim();
    if (value === "") {
      const items = [];
      while (i + 1 < lines.length && /^\s*-\s+/.test(lines[i + 1])) items.push(lines[++i].replace(/^\s*-\s+/, "").trim());
      fields[key] = items.length ? items : "";
    } else if (value.startsWith("[") && value.endsWith("]")) {
      fields[key] = value.slice(1, -1).split(",").map((s) => s.trim()).filter(Boolean);
    } else if (value.startsWith("{") && value.endsWith("}")) {
      fields[key] = Object.fromEntries(value.slice(1, -1).split(",").map((s) => s.trim()).filter(Boolean).map((s) => {
        const at = s.indexOf(":");
        return at < 0 ? [s, ""] : [s.slice(0, at).trim(), s.slice(at + 1).trim()];
      }));
    } else {
      fields[key] = value.replace(/^(["'])(.*)\1$/, "$2");
    }
  }
  return { fields };
}

function listFiles(dir, prefix = "") {
  if (!existsSync(dir)) return [];
  const files = [];
  for (const name of readdirSync(dir).sort()) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) files.push(...listFiles(full, `${prefix}${name}/`));
    else files.push(`${prefix}${name}`);
  }
  return files;
}

/** The path of a material inside the store from its ref, or null when the ref is not of the scheme of rules.json (history.materials). */
function materialPath(ref, materials) {
  const match = typeof ref === "string" ? new RegExp(materials.refPattern).exec(ref) : null;
  const path = match?.[1];
  return path === undefined || posix.isAbsolute(path) || path.split("/").includes("..") ? null : path;
}

/** Everything the files say, with the problems found while reading them: `{ project, decisions, runs, artifacts, findings }`. */
function load(root, rules) {
  const h = rules.history;
  const findings = [];
  const add = (code, file, message) => findings.push({ code, file, message });
  const { project, errors } = readProject(root, rules);
  if (!project) {
    for (const message of errors) add("bad-record", PROJECT_FILE, message);
    return { project: null, decisions: [], runs: [], artifacts: [], findings };
  }
  const idPattern = new RegExp(h.idPattern);
  const decisions = [];
  const decisionDir = join(root, h.dirs.decisions);
  for (const name of existsSync(decisionDir) ? readdirSync(decisionDir).sort() : []) {
    if (!name.endsWith(".md")) continue;
    const file = `${h.dirs.decisions}/${name}`;
    const { fields, error } = parseRecord(readFileSync(join(decisionDir, name), "utf8"));
    if (error) { add("bad-record", file, error); continue; }
    const stem = name.slice(0, -3);
    const missing = h.decision.required.filter((key) => fields[key] === undefined || fields[key] === "" && !h.decision.lists.includes(key));
    if (missing.length) add("bad-record", file, `нет полей: ${missing.join(", ")}`);
    const unknown = Object.keys(fields).filter((key) => ![...h.decision.required, ...h.decision.optional].includes(key));
    if (unknown.length) add("bad-record", file, `неизвестные поля: ${unknown.join(", ")}`);
    if (fields.id !== undefined && fields.id !== stem) add("bad-record", file, `id «${fields.id}» не совпадает с именем файла «${stem}»`);
    if (!idPattern.test(String(fields.id ?? stem))) add("bad-record", file, `id вида ${h.idPattern}`);
    if (fields.status !== undefined && !h.decision.statuses.includes(fields.status)) add("bad-record", file, `status «${fields.status}»: допустимо ${h.decision.statuses.join(", ")}`);
    decisions.push({ file, id: fields.id ?? stem, fields, title: fields.reason ?? "" });
  }
  const runs = [];
  const runsDir = join(root, h.dirs.runs);
  for (const name of existsSync(runsDir) ? readdirSync(runsDir).sort() : []) {
    if (!statSync(join(runsDir, name)).isDirectory()) continue;
    const dir = `${h.dirs.runs}/${name}`;
    const file = `${dir}/README.md`;
    if (!existsSync(join(root, file))) { add("bad-record", dir, "нет README.md запуска"); continue; }
    const { fields, error } = parseRecord(readFileSync(join(root, file), "utf8"));
    if (error) { add("bad-record", file, error); continue; }
    const missing = h.run.required.filter((key) => fields[key] === undefined);
    if (missing.length) add("bad-record", file, `нет полей: ${missing.join(", ")}`);
    const unknown = Object.keys(fields).filter((key) => ![...h.run.required, ...h.run.optional].includes(key));
    if (unknown.length) add("bad-record", file, `неизвестные поля: ${unknown.join(", ")}`);
    if (!idPattern.test(name)) add("bad-record", dir, `имя запуска вида ${h.idPattern}`);
    if (fields.outcome !== undefined && !h.run.outcomes.includes(fields.outcome)) add("bad-record", file, `outcome «${fields.outcome}»: допустимо ${h.run.outcomes.join(", ")}`);
    runs.push({ file, dir, id: name, fields, title: fields.goal ?? "" });
  }
  const artifacts = [];
  for (const run of runs) {
    const listFile = `${run.dir}/${h.artifacts.file}`;
    if (!existsSync(join(root, listFile))) continue;
    let parsed;
    try { parsed = JSON.parse(readFileSync(join(root, listFile), "utf8")); } catch { add("bad-record", listFile, "не JSON"); continue; }
    if (!Array.isArray(parsed?.artifacts)) { add("bad-record", listFile, "ожидается {\"artifacts\": [...]}"); continue; }
    parsed.artifacts.forEach((row, i) => {
      const where = `${listFile}[${i}]`;
      if (typeof row?.id !== "string" || !idPattern.test(row.id)) { add("bad-record", listFile, `${where}: нет id вида ${h.idPattern}`); return; }
      if (!h.artifacts.states.includes(row.state)) add("bad-record", listFile, `${row.id}: state «${row.state}», допустимо ${h.artifacts.states.join(", ")}`);
      if (row.path === undefined && row.ref === undefined) add("bad-record", listFile, `${row.id}: нужен path или ref с версией`);
      if (row.path !== undefined && !/^[0-9a-f]{64}$/.test(row.sha256 ?? "")) add("bad-record", listFile, `${row.id}: нужен sha256`);
      if (row.ref !== undefined) {
        const m = h.materials;
        if (row.path !== undefined) add("bad-record", listFile, `${row.id}: path и ref вместе: материал либо в запуске, либо во внешнем хранилище`);
        if (!/^[0-9a-f]{64}$/.test(row.sha256 ?? "")) add("bad-record", listFile, `${row.id}: у внешнего материала (ref) обязателен sha256 самого материала`);
        if (typeof row.version !== "string" || !new RegExp(m.versionPattern).test(row.version)) add("bad-record", listFile, `${row.id}: у ref нужна version вида ${m.versionPattern}`);
        if (materialPath(row.ref, m) === null) add("bad-record", listFile, `${row.id}: ref «${row.ref}» не вида ${m.refPattern} (путь без «..» и без начального «/»)`);
      }
      artifacts.push({ file: listFile, run: run.id, runDir: run.dir, projectId: row.project_id ?? parsed.project_id, ...row });
    });
  }
  return { project, decisions, runs, artifacts, findings };
}

/** What the project's history does not hold together, as `[{ code, file, message }]`. */
export function checkHistory(root, { rules = loadRules(), store } = {}) {
  const h = rules.history;
  const { project, decisions, runs, artifacts, findings } = load(root, rules);
  if (!project) return findings;
  const add = (code, file, message) => findings.push({ code, file, message });
  let level;
  const accessPath = join(root, h.access.file);
  if (existsSync(accessPath)) {
    try { level = JSON.parse(readFileSync(accessPath, "utf8")).level; } catch { add("bad-record", h.access.file, "не JSON"); level = undefined; }
  }
  if (level === "separate" && basename(dirname(resolve(root))) === rules.layout.sharedProjects) {
    add("confidential-in-shared", h.access.file, `уровень separate обещает раздельные права, а проект лежит в общем репозитории (${rules.layout.sharedProjects}/<id>/): вынесите его в отдельный корень`);
  }
  const decisionById = new Map(decisions.map((d) => [d.id, d]));
  const runById = new Map(runs.map((r) => [r.id, r]));
  const artifactById = new Map(artifacts.map((a) => [a.id, a]));

  // One namespace for decisions, runs and artifacts: an ID names exactly one thing.
  const seen = new Map();
  for (const [kind, list] of [["решение", decisions], ["запуск", runs], ["артефакт", artifacts]]) {
    for (const item of list) {
      if (seen.has(item.id)) add("duplicate-id", item.file, `ID «${item.id}» уже занят (${seen.get(item.id)})`);
      else seen.set(item.id, `${kind}, ${item.file}`);
    }
  }

  for (const d of decisions) {
    for (const old of asList(d.fields.supersedes)) {
      const target = decisionById.get(old);
      if (!target) add("lost-link", d.file, `supersedes: решения «${old}» нет`);
      else if (target.fields.status !== "superseded") add("unsuperseded", d.file, `заменяет «${old}», но то остаётся в статусе ${target.fields.status}: прежнее решение становится superseded`);
    }
    for (const id of asList(d.fields.runs)) if (!runById.has(id)) add("lost-link", d.file, `runs: запуска «${id}» нет`);
    if (d.fields.status === "superseded" && !decisions.some((other) => asList(other.fields.supersedes).includes(d.id))) {
      add("unsuperseded", d.file, "superseded, но его никто не заменяет");
    }
  }
  for (const r of runs) {
    for (const id of asList(r.fields.decisions)) if (!decisionById.has(id)) add("lost-link", r.file, `decisions: решения «${id}» нет`);
    if (r.fields.reconciles !== undefined && !runById.has(r.fields.reconciles)) add("lost-link", r.file, `reconciles: запуска «${r.fields.reconciles}» нет`);
  }

  // Files in approved/ and results/ are accounted for; an approved one never changes or gets replaced without a trace.
  const rejectedHashes = new Set(artifacts.filter((a) => a.state === "rejected" && a.sha256).map((a) => a.sha256));
  const rowsByRun = new Map();
  for (const a of artifacts) rowsByRun.set(a.run, [...(rowsByRun.get(a.run) ?? []), a]);
  for (const r of runs) {
    const rows = rowsByRun.get(r.id) ?? [];
    const seenPaths = new Set();
    for (const a of rows) {
      if (a.projectId !== undefined && a.projectId !== project.project_id) add("foreign-result", a.file, `${a.id}: результат проекта «${a.projectId}», а этот проект «${project.project_id}»`);
      for (const field of ["path", "source"]) {
        const value = a[field];
        if (typeof value !== "string") continue;
        if (posix.isAbsolute(value) || value.split("/").includes("..") || value.startsWith("projects/")) add("foreign-result", a.file, `${a.id}: ${field} «${value}» выходит за запуск «${r.id}»`);
      }
      if (typeof a.path === "string" && !posix.isAbsolute(a.path) && !a.path.split("/").includes("..")) {
        const full = join(root, r.dir, a.path);
        if (!existsSync(full)) add("lost-link", a.file, `${a.id}: файла ${r.dir}/${a.path} нет`);
        else if (/^(approved|results)\//.test(a.path) && a.state !== "draft" && sha(readFileSync(full)) !== a.sha256) {
          add("approved-without-history", `${r.dir}/${a.path}`, `${a.id}: файл изменён после одобрения (sha256 не совпадает); новая редакция идёт отдельным артефактом с replaces`);
        }
        if (a.path.startsWith("approved/") && a.state === "approved") {
          if (seenPaths.has(a.path)) add("approved-without-history", a.file, `${a.id}: путь ${a.path} одобрен второй раз без replaces`);
          seenPaths.add(a.path);
        }
      }
      if (a.replaces !== undefined) {
        const old = artifactById.get(a.replaces);
        if (!old) add("lost-link", a.file, `${a.id}: replaces «${a.replaces}» — такого артефакта нет`);
        else if (old.state !== "superseded") add("unsuperseded", a.file, `${a.id} заменяет «${a.replaces}», но тот остаётся в состоянии ${old.state}`);
      }
      if (a.decision !== undefined) {
        const decision = decisionById.get(a.decision);
        if (!decision) add("lost-link", a.file, `${a.id}: decision «${a.decision}» нет`);
        else if (decision.fields.status === "rejected" && ["approved", "superseded"].includes(a.state)) add("rejected-in-approved", a.file, `${a.id}: одобрен по решению «${a.decision}» со status rejected`);
      }
      if (a.state === "superseded" && !artifacts.some((other) => other.replaces === a.id)) add("unsuperseded", a.file, `${a.id}: superseded, но его никто не заменяет`);
    }
    const listed = new Set(rows.map((a) => a.path));
    for (const folder of ["approved", "results"]) {
      for (const name of listFiles(join(root, r.dir, folder), `${folder}/`)) {
        const file = `${r.dir}/${name}`;
        const data = readFileSync(join(root, file));
        if (folder === "approved" && rejectedHashes.has(sha(data))) add("rejected-in-approved", file, "содержимое совпадает с отклонённым черновиком");
        if (!listed.has(name)) add("approved-without-history", file, `файла нет в ${r.dir}/${h.artifacts.file}: одобренное и результат записываются с sha256 и источником`);
      }
    }
  }

  // External materials: with a store, every ref has to be found there with the hash the artifact recorded.
  if (store !== undefined) {
    for (const a of artifacts) {
      const path = a.ref === undefined ? null : materialPath(a.ref, h.materials);
      if (path === null || typeof a.version !== "string" || !new RegExp(h.materials.versionPattern).test(a.version)) continue;
      const file = join(store, h.materials.file.replace("{path}", path).replace("{version}", a.version));
      if (!existsSync(file) || !statSync(file).isFile()) add("lost-material", a.file, `${a.id}: материала ${a.ref}@${a.version} нет в хранилище`);
      else if (sha(readFileSync(file)) !== a.sha256) add("changed-material", a.file, `${a.id}: материал ${a.ref}@${a.version} в хранилище не тот, что записан (sha256 не совпадает)`);
    }
  }

  // An external action whose outcome is unknown is checked against the real world before anything repeats it.
  const ordered = [...runs].sort((a, b) => `${a.fields.at ?? ""}|${a.id}`.localeCompare(`${b.fields.at ?? ""}|${b.id}`));
  ordered.forEach((later, i) => {
    const action = later.fields.external?.action;
    if (!action) return;
    for (const earlier of ordered.slice(0, i)) {
      if (earlier.fields.external?.action !== action || earlier.fields.external?.outcome !== "unknown") continue;
      const settled = ordered.slice(0, i + 1).some((r) => r.fields.reconciles === earlier.id);
      if (!settled) add("unreconciled-external", later.file, `«${action}» уже шло в запуске «${earlier.id}» с неизвестным исходом: сначала сверка (reconciles: ${earlier.id})`);
    }
  });
  return findings.sort((a, b) => `${a.file}|${a.code}|${a.message}`.localeCompare(`${b.file}|${b.code}|${b.message}`));
}

/** The whole index, from the files alone. It holds everything (and the access table): it is private to the system. */
export function buildIndex(root, { rules = loadRules() } = {}) {
  const h = rules.history;
  const { project, decisions, runs, artifacts } = load(root, rules);
  if (!project) return { project_id: null, owner: null, records: [], access: {} };
  const successors = (list, field) => {
    const map = new Map();
    for (const item of list) for (const old of asList(item[field])) map.set(old, [...(map.get(old) ?? []), item.id]);
    return map;
  };
  const replacedDecisions = successors(decisions.map((d) => ({ id: d.id, supersedes: d.fields.supersedes })), "supersedes");
  const replacedArtifacts = successors(artifacts, "replaces");
  const records = [];
  for (const d of decisions) {
    records.push({
      kind: "decision", id: d.id, title: d.title, status: d.fields.status, owner: d.fields.approved_by, at: d.fields.at,
      options: asList(d.fields.options), supersedes: asList(d.fields.supersedes), supersededBy: replacedDecisions.get(d.id) ?? [],
      runs: asList(d.fields.runs), ...(d.fields.canon !== undefined ? { canon: d.fields.canon } : {}), file: d.file,
    });
  }
  for (const r of runs) {
    const f = r.fields;
    records.push({
      kind: "run", id: r.id, title: r.title, executor: f.executor, outcome: f.outcome, at: f.at, decisions: asList(f.decisions),
      skills: asList(f.skills), inputs: asList(f.inputs), method: f.method, evidence: asList(f.evidence), next: f.next,
      ...(f.external !== undefined ? { external: f.external } : {}), ...(f.reconciles !== undefined ? { reconciles: f.reconciles } : {}), file: r.file,
    });
  }
  for (const a of artifacts) {
    records.push({
      kind: "artifact", id: a.id, title: a.path ?? a.ref, run: a.run, state: a.state, ...(a.path !== undefined ? { path: a.path, sha256: a.sha256 } : { ref: a.ref, version: a.version }),
      source: a.source, replaces: a.replaces, supersededBy: replacedArtifacts.get(a.id) ?? [], decision: a.decision, file: a.file,
    });
  }
  const order = { decision: 0, run: 1, artifact: 2 };
  records.sort((x, y) => order[x.kind] - order[y.kind] || x.id.localeCompare(y.id));
  const accessFile = join(root, h.access.file);
  let access = {};
  try { access = JSON.parse(readFileSync(accessFile, "utf8")).items ?? {}; } catch { access = {}; }
  const clean = (record) => Object.fromEntries(Object.entries(record).filter(([, v]) => v !== undefined));
  return { project_id: project.project_id, owner: project.owner, records: records.map(clean), access };
}

const LINKS = { decision: ["supersedes", "supersededBy", "runs"], run: ["decisions", "reconciles"], artifact: ["replaces", "supersededBy", "decision", "run"] };

/** Whether the principal may read what the holder (a decision or a run) stands for: the owner always, others only when named or everyone ("*"). */
function mayRead(index, principal, holder) {
  if (principal === index.owner) return true;
  const readers = index.access[holder]?.readers ?? [];
  return readers.includes(principal) || readers.includes("*");
}

/** What a principal may see: only records they may read, and a link to a closed one says it is closed, without naming it. */
export function viewFor(index, principal) {
  const mayReadRecord = (record) => mayRead(index, principal, record.kind === "artifact" ? record.run : record.id);
  const visible = new Set(index.records.filter(mayReadRecord).map((r) => r.id));
  const shown = (id) => (visible.has(id) ? id : { restricted: true });
  const records = index.records.filter(mayReadRecord).map((record) => {
    const copy = { ...record };
    for (const field of LINKS[record.kind]) {
      if (copy[field] === undefined) continue;
      copy[field] = Array.isArray(copy[field]) ? copy[field].map(shown) : shown(copy[field]);
    }
    return copy;
  });
  return { project_id: records.length || principal === index.owner ? index.project_id : null, records };
}

/** Findings as the asker may see them: one about a record they cannot read is its code and «закрытая запись», nothing else. */
export function redactFindings(findings, index, principal, { rules = loadRules() } = {}) {
  const { decisions, runs } = rules.history.dirs;
  const holderRe = new RegExp(`(?:^|[^\\w/-])(?:${decisions}/([^/\\s),;]+)\\.md|${runs}/([^/\\s),;]+)(?:/|$|[),;\\s]))`, "g");
  const holderOf = (file) => new RegExp(`^(?:${decisions}/([^/]+)\\.md|${runs}/([^/]+)(?:/|$))`).exec(file ?? "")?.slice(1).find(Boolean);
  return findings.map((f) => {
    const holder = holderOf(f.file);
    if (holder !== undefined && !mayRead(index, principal, holder)) {
      return { code: f.code, file: null, message: "закрытая запись" };
    }
    if (typeof f.message === "string") {
      for (const match of f.message.matchAll(holderRe)) {
        const refHolder = match[1] || match[2];
        if (refHolder && !mayRead(index, principal, refHolder)) {
          return { code: f.code, file: f.file, message: "конфликт с закрытой записью" };
        }
      }
    }
    return f;
  });
}

/** Records the principal may read whose text holds every word of the query (ID, goal, reason, people, outcome, evidence). */
export function findRecords(index, principal, query) {
  const words = String(query).toLowerCase().split(/\s+/).filter(Boolean);
  const view = viewFor(index, principal);
  const text = (record) => JSON.stringify(Object.fromEntries(Object.entries(record).filter(([key]) => !["file", "sha256"].includes(key)))).toLowerCase();
  return { project_id: view.project_id, records: view.records.filter((record) => words.every((word) => text(record).includes(word))) };
}

function main(argv) {
  const [command, root, ...rest] = argv;
  if (!["index", "check", "find"].includes(command) || !root) {
    console.error("usage: history.mjs index <root> (--as <who> | --write) | check <root> [--as <who>] [--store <dir>] | find <root> --as <who> <query…>");
    return 2;
  }
  const at = rest.indexOf("--as");
  const who = at < 0 ? undefined : rest[at + 1];
  if (at >= 0 && !who) { console.error("--as: назовите, от чьего имени"); return 2; }
  const storeAt = rest.indexOf("--store");
  const store = storeAt < 0 ? undefined : rest[storeAt + 1];
  if (storeAt >= 0 && !store) { console.error("--store: назовите папку хранилища материалов"); return 2; }
  if (command === "check") {
    const findings = checkHistory(root, { store });
    const index = buildIndex(root);
    const shown = redactFindings(findings, index, who ?? "");
    for (const f of shown) console.error(f.file ? `${f.code}: ${f.file}: ${f.message}` : `${f.code}: ${f.message}`);
    // Without a store a ref is only a link: say so, for the records the asker may read (the count of closed ones would tell they exist).
    const unchecked = store === undefined ? viewFor(index, who ?? "").records.filter((r) => r.kind === "artifact" && r.ref !== undefined).length : 0;
    if (unchecked) console.log(`внешние материалы не проверены: ${unchecked} (передайте --store <папка хранилища>)`);
    return findings.length ? 1 : 0;
  }
  const index = buildIndex(root);
  if (command === "index" && rest.includes("--write")) {
    // On disk goes only what everyone in the project may see; the closed part is computed per request and never stored.
    const dir = join(root, loadRules().history.dirs.index);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "index.json"), `${JSON.stringify(viewFor(index, "*"), null, 2)}\n`);
    return 0;
  }
  if (!who) { console.error(`${command}: нужно --as <кто спрашивает>; без этого индекс не выдаётся (--as — заявление вызывающего, а не проверка прав)`); return 2; }
  if (command === "index") { process.stdout.write(`${JSON.stringify(viewFor(index, who), null, 2)}\n`); return 0; }
  const words = rest.filter((word, i) => word !== "--as" && rest[i - 1] !== "--as");
  process.stdout.write(`${JSON.stringify(findRecords(index, who, words.join(" ")), null, 2)}\n`);
  return 0;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) process.exitCode = main(process.argv.slice(2));
