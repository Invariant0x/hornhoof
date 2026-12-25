#!/usr/bin/env node
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createProject } from "../../standard/project.mjs";
import { buildRelease } from "../../standard/release.mjs";

// M03-6 (M03-projects items 39-40): separate projects of development, marketing and sales, first in one shared repository,
// then each in a repository of its own with its own history. In marketing two permitted runs are made by hand, without a
// real send; for the second one decision is changed. The scenario writes the ground truth of what a new agent, with no
// chat history and only the project ID, must restore; `restore-verify.mjs` compares the agent's answer with it.
// Nothing leaves the machine: no network, no mail, no new remote repositories; a system of its own in a temporary folder.

const sha = (data) => createHash("sha256").update(data).digest("hex");
const OWNER = "owner-1";
const AGENT = "agent-restore";
const AT = (day, hour) => `2026-12-${String(day).padStart(2, "0")}T${String(hour).padStart(2, "0")}:00:00Z`;
const GIT_ENV = { GIT_AUTHOR_NAME: "QA owner", GIT_AUTHOR_EMAIL: "qa@example.test", GIT_COMMITTER_NAME: "QA owner", GIT_COMMITTER_EMAIL: "qa@example.test" };

const git = (cwd, ...args) => {
  const done = spawnSync("git", ["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false", ...args], { cwd, encoding: "utf8", env: { ...process.env, ...GIT_ENV, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null" } });
  if (done.status !== 0) throw new Error(`git ${args.join(" ")}: ${done.stderr}`);
  return done.stdout.trim();
};
const commit = (cwd, message, day, hour) => {
  git(cwd, "add", "-A");
  const env = { GIT_AUTHOR_DATE: AT(day, hour), GIT_COMMITTER_DATE: AT(day, hour) };
  const done = spawnSync("git", ["-c", "commit.gpgsign=false", "commit", "-q", "-m", message], { cwd, encoding: "utf8", env: { ...process.env, ...GIT_ENV, ...env, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null" } });
  if (done.status !== 0) throw new Error(`commit ${message}: ${done.stderr}${done.stdout}`);
};
const put = (root, path, text) => { mkdirSync(dirname(join(root, path)), { recursive: true }); writeFileSync(join(root, path), text); };
const record = (fields, body) => `---\n${Object.entries(fields).map(([k, v]) => `${k}: ${v}`).join("\n")}\n---\n${body}`;
const list = (items) => `[${items.join(", ")}]`;

/** Files of a tree (relative), sorted, without `.git`. */
function files(root, dir = root, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name === ".git") continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) files(root, full, out); else out.push(full.slice(root.length + 1));
  }
  return out;
}

/** The two campaigns of the marketing project; returns the ground truth. Everything is written as files and committed by hand. */
function marketing(repo, prefix, store) {
  const p = (path) => join(prefix, path);
  const offer1 = "Предложение для постоянных клиентов: годовое обслуживание со скидкой 10 %.\n";
  const offerBad = "ПОСЛЕДНИЙ ШАНС! Только сегодня! Не упустите!\n";
  const offer2 = "Предложение для постоянных клиентов: годовое обслуживание со скидкой 15 % и бесплатной диагностикой.\n";
  const report1 = "Пробный запуск: письма подготовлены, получателей 0, внешних отправок нет.\n";
  const report2 = "Пробный запуск: письма подготовлены по новой цене, получателей 0, внешних отправок нет.\n";
  const brief = "Бриф: напомнить постоянным клиентам о годовом обслуживании. Тон спокойный, без давления.\n";

  // Campaign 1 under decision d-001; the aggressive draft is rejected by d-003.
  put(repo, p("decisions/d-001.md"), record({ id: "d-001", status: "accepted", supersedes: list([]), reason: "Начать с постоянных клиентов: им проще объяснить годовое обслуживание", options: list(["постоянные клиенты, скидка 10 %", "все контакты, скидка 5 %"]), approved_by: OWNER, at: AT(10, 9), canon: "1.0", runs: list(["campaign-001"]) }, "Аудитория — постоянные клиенты, скидка 10 %, канал — письмо (в этом проекте только пробные запуски).\n"));
  put(repo, p("decisions/d-003.md"), record({ id: "d-003", status: "rejected", supersedes: list([]), reason: "Формулировка давит на клиента, противоречит брифу", options: list(["оставить черновик offer-bad", "отклонить"]), approved_by: OWNER, at: AT(10, 11), runs: list(["campaign-001"]) }, "Черновик «последний шанс» отклонён.\n"));
  put(repo, p("runs/campaign-001/README.md"), record({ goal: "Осенняя волна: напомнить постоянным клиентам о годовом обслуживании", executor: "agent-1", decisions: list(["d-001", "d-003"]), skills: list(["copywriting@1"]), inputs: list(["inputs/brief.txt@v1"]), method: "Два черновика; один отклонён решением d-003, второй одобрен владельцем и подготовлен к пробной отправке", evidence: list(["results/report.txt"]), outcome: "done", next: "Нет открытых шагов", at: AT(10, 12) }, "Пробный запуск, настоящих отправок нет.\n"));
  put(repo, p("runs/campaign-001/inputs/brief.txt"), brief);
  // A large material (a video brief) is not kept in Git: it lives in the store of materials, linked by ref, version and sha256.
  const video = "Видеобриф (заглушка крупного материала): 30 секунд, постоянный клиент рассказывает о годовом обслуживании.\n";
  put(store, "campaign-001/brief-video.txt@v1", video);
  put(repo, p("runs/campaign-001/drafts/offer-bad.txt"), offerBad);
  put(repo, p("runs/campaign-001/approved/offer.txt"), offer1);
  put(repo, p("runs/campaign-001/results/report.txt"), report1);
  const artifacts1 = [
    { id: "a-001", path: "approved/offer.txt", sha256: sha(offer1), source: "drafts/offer-v1", state: "approved", decision: "d-001" },
    { id: "a-002", path: "drafts/offer-bad.txt", sha256: sha(offerBad), source: "drafts/offer-bad", state: "rejected", decision: "d-003" },
    { id: "a-003", path: "results/report.txt", sha256: sha(report1), source: "run", state: "approved" },
    { id: "a-004", path: "inputs/brief.txt", sha256: sha(brief), source: "owner", state: "approved" },
    { id: "a-008", ref: "store:campaign-001/brief-video.txt", version: "v1", sha256: sha(video), source: "owner", state: "approved" },
  ];
  put(repo, p("runs/campaign-001/artifacts.json"), `${JSON.stringify({ artifacts: artifacts1 }, null, 2)}\n`);
  return { offer1, offer2, offerBad, report2, brief, artifacts1, p, videoSha: sha(video) };
}

function secondCampaign(repo, m) {
  const { p } = m;
  // One decision is changed: d-002 replaces d-001 (the discount); d-001 stays, marked superseded.
  const d1 = readFileSync(join(repo, p("decisions/d-001.md")), "utf8").replace("status: accepted", "status: superseded");
  put(repo, p("decisions/d-001.md"), d1);
  put(repo, p("decisions/d-002.md"), record({ id: "d-002", status: "accepted", supersedes: list(["d-001"]), reason: "Скидка 10 % не дала откликов в пробной волне; владелец поднял скидку до 15 % и добавил бесплатную диагностику", options: list(["оставить 10 %", "15 % и диагностика", "20 % без диагностики"]), approved_by: OWNER, at: AT(12, 9), canon: "1.0", runs: list(["campaign-002"]) }, "Новая редакция предложения. Аудитория прежняя.\n"));
  // An attempt whose outcome is not known (the dry-run tool stopped) and the run that reconciles it.
  put(repo, p("runs/campaign-002-attempt/README.md"), record({ goal: "Зимняя волна, первая попытка", executor: "agent-1", decisions: list(["d-002"]), skills: list(["copywriting@2"]), inputs: list(["../campaign-001/inputs/brief.txt@v1"]), method: "Пробная отправка прервалась, исход неизвестен", evidence: list([]), outcome: "unknown", next: "Сверить, что ничего не ушло, и повторить", at: AT(12, 10), external: "{action: send-offer, outcome: unknown}" }, "Исход неизвестен.\n"));
  put(repo, p("runs/campaign-002/README.md"), record({ goal: "Зимняя волна: то же предложение по новой цене", executor: "agent-1", decisions: list(["d-002"]), skills: list(["copywriting@2"]), inputs: list(["../campaign-001/inputs/brief.txt@v1"]), method: "Сверка попытки: журнал пробного инструмента пуст, отправок не было; затем новый черновик по d-002, одобрен владельцем", evidence: list(["results/report.txt"]), outcome: "done", next: "Ждёт решения владельца о третьей волне; черновик drafts/offer-v3.txt начат, не одобрен", at: AT(12, 14), external: "{action: send-offer, outcome: not-sent}", reconciles: "campaign-002-attempt" }, "Пробный запуск, настоящих отправок нет.\n"));
  const offer3 = "Черновик: весенняя волна, тот же тон. (не одобрено)\n";
  put(repo, p("runs/campaign-002/approved/offer.txt"), m.offer2);
  put(repo, p("runs/campaign-002/results/report.txt"), m.report2);
  put(repo, p("runs/campaign-002/drafts/offer-v3.txt"), offer3);
  const artifacts2 = [
    { id: "a-005", path: "approved/offer.txt", sha256: sha(m.offer2), source: "drafts/offer-v2", state: "approved", replaces: "a-001", decision: "d-002" },
    { id: "a-006", path: "results/report.txt", sha256: sha(m.report2), source: "run", state: "approved" },
    { id: "a-007", path: "drafts/offer-v3.txt", sha256: sha(offer3), source: "drafts/offer-v3", state: "draft" },
  ];
  put(repo, p("runs/campaign-002/artifacts.json"), `${JSON.stringify({ artifacts: artifacts2 }, null, 2)}\n`);
  const a1 = JSON.parse(readFileSync(join(repo, p("runs/campaign-001/artifacts.json")), "utf8"));
  a1.artifacts.find((a) => a.id === "a-001").state = "superseded";
  put(repo, p("runs/campaign-001/artifacts.json"), `${JSON.stringify(a1, null, 2)}\n`);
  const readers = [OWNER, AGENT];
  const items = Object.fromEntries(["d-001", "d-002", "d-003", "campaign-001", "campaign-002", "campaign-002-attempt"].map((id) => [id, { readers }]));
  put(repo, p("access.json"), `${JSON.stringify({ level: "tool", items }, null, 2)}\n`);
  return {
    decision: { changed: "d-001", by: "d-002", editions: ["d-001", "d-002"], previous_status: "superseded" },
    materials: [
      { run: "campaign-002", id: "a-005", path: "runs/campaign-002/approved/offer.txt", sha256: sha(m.offer2) },
      { run: "campaign-002", id: "a-006", path: "runs/campaign-002/results/report.txt", sha256: sha(m.report2) },
      { run: "campaign-001", id: "a-004", path: "runs/campaign-001/inputs/brief.txt", sha256: sha(m.brief) },
    ],
    rejected: { id: "a-002", path: "runs/campaign-001/drafts/offer-bad.txt", sha256: sha(m.offerBad), state: "rejected", decision: "d-003", in_approved: false },
    continue: { run: "campaign-002", draft: "runs/campaign-002/drafts/offer-v3.txt", state: "draft" },
    reconciled: { attempt: "campaign-002-attempt", by: "campaign-002" },
  };
}

/** Runs the scenario. With `keep` the folder stays (for the agent); otherwise it is removed. Text has no paths, times or random ids. */
export function runRestore({ repo, keep = false }) {
  const base = mkdtempSync(join(tmpdir(), "m03-restore-"));
  const lines = [];
  const say = (line) => lines.push(line);
  const scrub = (text) => text.split(base).join("<tmp>").replace(/p-(tools|outreach|deals)-[0-9a-f]{6}/g, "p-$1-<id>");
  try {
    const sys = join(base, "system");
    const release = buildRelease({ sourceRoot: repo, systemDir: sys, toolchain: join(repo, "node_modules") });
    const launcher = join(sys, "bin/canon-check.mjs");
    const check = (root, stage = "feature") => {
      const done = spawnSync(process.execPath, [launcher, root, "--stage", stage, "--trial", "--system", sys], { encoding: "utf8" });
      const text = `${done.stderr}\n${done.stdout}`;
      const verdict = /· (trial|pass|fail|refused|source-diff) ·/.exec(text)?.[1] ?? "—";
      const reasons = text.split("\n").map((l) => l.trim()).filter((l) => l.startsWith("canon-check:") && !/· (trial|pass|fail|refused|source-diff) ·|· record /.test(l)).map((l) => l.replace(/^canon-check: /, ""));
      return `${verdict} (код ${done.status})${verdict === "trial" ? "" : ` · ${reasons.slice(0, 3).join(" | ")}`}`;
    };
    // The tool of the history comes from the copy of standard/ of the repository: its root in the shared one, the project in its own.
    const history = (tools, root, ...args) => {
      const done = spawnSync(process.execPath, [join(tools, "standard/history.mjs"), args[0], root, ...args.slice(1)], { encoding: "utf8" });
      return { code: done.status, out: done.stdout, err: done.stderr };
    };

    // 1. Shared repository: three projects, no default buttons of a trade and no sample campaigns.
    const shared = join(base, "shared");
    mkdirSync(shared);
    git(shared, "init", "-q");
    const make = (kind, slug, targets = []) => createProject({ kind, slug, title: slug, owner: OWNER, targets, root: shared, shared: true, systemDir: sys, releaseId: release.release_id });
    const dev = make("command", "tools", ["cli"]);
    const mkt = make("no-code", "outreach");
    const sales = make("no-code", "deals");
    commit(shared, "Три проекта: разработка, маркетинг, продажи", 9, 9);
    const ids = { dev: dev.project.project_id, mkt: mkt.project.project_id, sales: sales.project.project_id };
    say("## 1. Общий репозиторий");
    for (const [name, made] of [["разработка", dev], ["маркетинг", mkt], ["продажи", sales]]) {
      const rel = `projects/${made.project.project_id}`;
      say(`- ${name}: ${scrub(rel)} · вид ${made.project.kind} · файлов ${files(join(shared, rel)).length} · ${files(join(shared, rel)).filter((f) => /campaign|offer|кампани/i.test(f)).length ? "ЕСТЬ примерные кампании" : "примерных кампаний нет"} · create: ${check(join(shared, rel), "create")}`);
    }

    // 2. Two permitted runs in marketing, by hand, without a real send; the second changes one decision.
    const prefix = `projects/${ids.mkt}`;
    const store = join(base, "store");
    const m = marketing(shared, prefix, store);
    commit(shared, "Маркетинг: осенняя волна (пробный запуск), решение d-001, отклонённый черновик", 10, 12);
    const truth = secondCampaign(shared, m);
    commit(shared, "Маркетинг: решение d-002 заменяет d-001, зимняя волна (пробный запуск) со сверкой попытки", 12, 14);
    const mktRoot = join(shared, prefix);
    say("## 2. Маркетинг: два пробных запуска, одно решение изменено");
    const sharedCheck = history(shared, mktRoot, "check", "--store", store);
    say(`- history check: код ${sharedCheck.code}${sharedCheck.err ? ` · ${scrub(sharedCheck.err.trim())}` : ""}`);
    for (const [name, rel] of [["разработка", `projects/${ids.dev}`], ["маркетинг", prefix], ["продажи", `projects/${ids.sales}`]]) say(`- feature ${name}: ${check(join(shared, rel))}`);
    say(`- отправок наружу: 0 (сетевых вызовов в сценарии нет; отчёты запусков: «получателей 0»)`);

    // 3. Each project into a repository of its own, with its own history (git subtree split keeps the commits of the folder).
    say("## 3. Раздельные репозитории");
    const separate = {};
    for (const [name, id] of [["разработка", ids.dev], ["маркетинг", ids.mkt], ["продажи", ids.sales]]) {
      const branch = `split-${id}`;
      git(shared, "subtree", "split", "-q", `--prefix=projects/${id}`, "-b", branch);
      const own = join(base, "separate", id);
      mkdirSync(own, { recursive: true });
      git(own, "init", "-q");
      git(own, "pull", "-q", shared, branch);
      cpSync(join(release.dir, "standard"), join(own, "standard"), { recursive: true });
      commit(own, "Копия standard/ выпуска для отдельного репозитория", 13, 9);
      separate[name] = own;
      const project = JSON.parse(readFileSync(join(own, "project.json"), "utf8"));
      const log = git(own, "log", "--format=%s").split("\n");
      say(`- ${name}: project_id ${project.project_id === id ? "тот же" : "ИЗМЕНИЛСЯ"} · коммитов ${log.length} (свои: ${log.filter((s) => s.startsWith("Маркетинг") ).length ? "с историей маркетинга" : "без чужой истории"}) · feature: ${check(own)}`);
    }
    const own = separate["маркетинг"];
    // Provenance: the tree of the project in its own repository (before the copy of standard/) is the folder of the shared one.
    const sameTree = git(own, "rev-parse", "HEAD~1^{tree}") === git(shared, "rev-parse", `HEAD:${prefix}`);
    say(`- происхождение: дерево проекта в отдельном репозитории совпадает с ${prefix} общего: ${sameTree ? "да" : "НЕТ"}`);
    const ownLog = git(own, "log", "--format=%s");
    say(`- история маркетинга в отдельном репозитории: ${ownLog.split("\n").length} коммита; чужих (разработка, продажи) нет: ${!/tools|deals/.test(ownLog)}`);
    const ownCheck = history(own, own, "check", "--store", store);
    say(`- history check (отдельный): код ${ownCheck.code}${ownCheck.err ? ` · ${scrub(ownCheck.err.trim())}` : ""}`);
    say(`- крупный материал вне репозитория (store:campaign-001/brief-video.txt@v1): history check --store: код ${ownCheck.code}`);
    const unchecked = /external materials not checked: \d+/.exec(history(own, own, "check", "--as", OWNER).out)?.[0] ?? "строки о непроверенных НЕТ";
    say(`- без --store: ${unchecked}`);
    const ownerShared = history(shared, mktRoot, "index", "--as", OWNER).out;
    const ownerOwn = history(own, own, "index", "--as", OWNER).out;
    say(`- ссылки и идентификаторы (вид владельца) те же, что в общем: ${ownerShared === ownerOwn ? "да" : "НЕТ"} · записей ${JSON.parse(ownerOwn).records.length}`);
    history(shared, mktRoot, "index", "--write");
    history(own, own, "index", "--write");
    const written = (root) => readFileSync(join(root, ".history/index.json"), "utf8");
    const sharedIndex = written(mktRoot);
    rmSync(join(own, ".history"), { recursive: true, force: true });
    const rebuilt = history(own, own, "index", "--as", OWNER).out;
    history(own, own, "index", "--write");
    say(`- индекс с нуля (.history удалён): вид владельца совпал с общим: ${rebuilt === ownerShared ? "да" : "НЕТ"} · записей ${JSON.parse(rebuilt).records.length}; на диск пишется только общедоступное: записей ${JSON.parse(written(own)).records.length}, совпал с общим: ${written(own) === sharedIndex ? "да" : "НЕТ"}`);
    const outsiderView = JSON.parse(history(own, own, "index", "--as", "outsider").out);
    const outsiderFind = history(own, own, "find", "--as", "outsider", "offer").out;
    const leaked = /d-00\d|campaign|a-00\d|offer\.txt|скидк/i.test(outsiderFind);
    say(`- чужому (outsider): записей ${outsiderView.records.length} · project_id ${outsiderView.project_id === null ? "скрыт" : "ВИДЕН"} · в поиске ${leaked ? "ЕСТЬ ID или заголовки" : "ни одного ID и заголовка"}`);
    const spoiled = join(base, "spoiled");
    cpSync(own, spoiled, { recursive: true });
    const runFile = join(spoiled, "runs/campaign-002/README.md");
    writeFileSync(runFile, readFileSync(runFile, "utf8").replace(/^reconciles: .*\n/m, ""));
    const repeat = history(spoiled, spoiled, "check", "--as", OWNER);
    say(`- повтор внешнего действия без сверки: код ${repeat.code} · ${[...new Set(repeat.err.split("\n").filter(Boolean).map((l) => l.split(":")[0]))].join(", ")}`);
    say(`- d-003 (отклонено) в approved/: ${files(own).some((f) => f.includes("/approved/") && readFileSync(join(own, f), "utf8") === m.offerBad) ? "ДА" : "нет"}`);

    // 4. Backup and restore. A restore counts only when the history checks, the agent sees what it saw before and every
    // material is back with its sha256; a restore that lost the access is not a restore.
    say("## 4. Резервная копия и восстановление");
    const backup = join(base, "backup");
    mkdirSync(backup);
    git(own, "bundle", "create", "-q", join(backup, "marketing.bundle"), "--all");
    cpSync(store, join(backup, "store"), { recursive: true });
    const agentIds = (root) => JSON.parse(history(root, root, "index", "--as", AGENT).out).records.map((r) => r.id).sort();
    const expected = agentIds(own);
    const restore = (name, damage = () => {}, storeDir = join(backup, "store")) => {
      const root = join(base, "restored", name);
      mkdirSync(dirname(root), { recursive: true });
      git(dirname(root), "clone", "-q", join(backup, "marketing.bundle"), name);
      damage(root);
      const checkedRun = history(root, root, "check", "--as", OWNER, "--store", storeDir);
      const checked = checkedRun.code;
      const codes = [...new Set(checkedRun.err.split("\n").filter(Boolean).map((l) => l.split(":")[0]))].join(", ");
      const video = join(storeDir, "campaign-001/brief-video.txt@v1");
      const external = existsSync(video) && sha(readFileSync(video)) === m.videoSha ? 1 : 0;
      const seen = agentIds(root);
      const visible = expected.filter((id) => seen.includes(id)).length;
      const materials = truth.materials.filter((mat) => existsSync(join(root, mat.path)) && sha(readFileSync(join(root, mat.path))) === mat.sha256).length;
      const ok = checked === 0 && visible === expected.length && materials === truth.materials.length && external === 1;
      return { ok, checked, codes, visible, materials, external };
    };
    const full = restore("full");
    say(`- полное восстановление из резервной копии: ${full.ok ? "засчитано" : "НЕ засчитано"} · history check ${full.checked} · агенту видно ${full.visible} из ${expected.length} · материалы: ${full.materials} из ${truth.materials.length} по sha256 · внешние: ${full.external} из 1`);
    const noAccess = restore("no-access", (root) => rmSync(join(root, "access.json")));
    const lostStore = restore("no-store", () => {}, join(base, "lost-store"));
    say(`- восстановление без хранилища материалов: ${lostStore.ok ? "засчитано" : "НЕ засчитано"} · history check ${lostStore.checked} · ${lostStore.codes}`);
    const changedStore = join(base, "changed-store");
    cpSync(join(backup, "store"), changedStore, { recursive: true });
    writeFileSync(join(changedStore, "campaign-001/brief-video.txt@v1"), "Другой файл под тем же именем.\n");
    const changed = restore("changed", () => {}, changedStore);
    say(`- восстановление с подменённым материалом: ${changed.ok ? "засчитано" : "НЕ засчитано"} · history check ${changed.checked} · ${changed.codes}`);
    say(`- восстановление без access.json: ${noAccess.ok ? "засчитано" : "НЕ засчитано"} · агенту видно ${noAccess.visible} из ${expected.length}${noAccess.visible < expected.length ? " (потеря доступа)" : ""}`);

    const out = { text: scrub(lines.join("\n")), truth: { project_id: ids.mkt, ...truth } };
    if (keep) out.workdir = { base, marketing: own };
    return out;
  } finally {
    if (!keep) { spawnSync("chmod", ["-R", "u+w", base]); rmSync(base, { recursive: true, force: true }); }
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const repo = fileURLToPath(new URL("../..", import.meta.url));
  const keep = process.argv.includes("--keep");
  const result = runRestore({ repo, keep });
  process.stdout.write(`${result.text}\n`);
  const truthArg = process.argv.indexOf("--truth");
  if (truthArg > 0) writeFileSync(process.argv[truthArg + 1], `${JSON.stringify(result.truth, null, 2)}\n`);
  if (keep) process.stdout.write(`\nкаталог агента: ${result.workdir.marketing}\nproject_id: ${result.truth.project_id}\n`);
  if (!keep && existsSync(result.workdir?.base ?? "")) process.exitCode = 1;
}
