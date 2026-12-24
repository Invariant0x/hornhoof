#!/usr/bin/env node
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { canonErrors } from "../../standard/canon.mjs";
import { hashTree } from "../../standard/canon/launcher.mjs";
import { loadRules } from "../../standard/canon/rules.mjs";
import { runStage } from "../../standard/canon-check.mjs";
import { addTarget, createProject } from "../../standard/project.mjs";
import { buildRelease } from "../../standard/release.mjs";

// M03-4: the proof run of the generator. Three projects are created from nothing in a system of its own (a copy of the
// QA release, never the real <system>): command, web, multi (web, ios, android; one engine, the slice place-object).
// For each: the tree, a repeat of the generation, add-target, a search for what is superfluous, canon-check --stage create --trial.
// Only the tree and the boundaries are proved here; native builds are in the log of the generator (A), a device is not touched.

const sha = (data) => createHash("sha256").update(data).digest("hex");
const ID = /p-[a-z0-9-]+-[0-9a-f]{6}/g;

/** Every file (relative path) and every folder (path with `/`) under a root, sorted. */
function entries(root) {
  const out = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) { out.push(`${relative(root, full)}/`); walk(full); } else out.push(relative(root, full));
    }
  };
  walk(root);
  return out;
}

/** The hash of a tree: path and content of every entry; with `normalize` the random project id is replaced by a mark. */
function treeHash(root, normalize) {
  const lines = entries(root).map((path) => (path.endsWith("/") ? `${path}\n` : `${path}\0${sha(normalize ? readFileSync(join(root, path), "utf8").replace(ID, "<id>") : readFileSync(join(root, path)))}\n`));
  return sha(lines.join(""));
}

/** What a generated project must not hold: empty files and folders, and branches of a target the project has not got. */
export function findSuperfluous(root, { targets }) {
  const found = [];
  const known = [...new Set(Object.values(loadRules().kinds).flatMap((kind) => kind.targets))];
  const unused = known.filter((target) => !targets.includes(target));
  for (const path of entries(root)) {
    if (path.endsWith("/")) {
      if (readdirSync(join(root, path)).length === 0) found.push(`пустая папка ${path}`);
      const parts = path.slice(0, -1).split("/");
      const last = parts.at(-1);
      const branch = (parts[0] === "src" && parts[1] === "slices" && parts[3] === "ui" && parts.length === 5)
        || (parts[0] === "src" && parts[1] === "platform" && parts[3] === "targets" && parts.length === 5)
        || (parts[0] === "src" && parts[1] === "app" && parts.length === 3);
      if (branch && unused.includes(last)) found.push(`неиспользуемая ветвь ${path} (цели ${last} нет в project.json)`);
    } else if (statSync(join(root, path)).size === 0) found.push(`пустой файл ${path}`);
  }
  return found;
}

const diff = (before, after) => {
  const files = (root) => new Map(entries(root).filter((p) => !p.endsWith("/")).map((p) => [p, sha(readFileSync(join(root, p)))]));
  const [a, b] = [files(before), files(after)];
  return {
    created: [...b.keys()].filter((p) => !a.has(p)).sort(),
    removed: [...a.keys()].filter((p) => !b.has(p)).sort(),
    changed: [...b.keys()].filter((p) => a.has(p) && a.get(p) !== b.get(p)).sort(),
  };
};

const copyTree = (from, to) => { mkdirSync(to, { recursive: true }); spawnSync("cp", ["-a", `${from}/.`, to]); };

/** The scenario. Returns `{ text, trees, results }`; the text has no paths of this machine, no times and no random ids. */
export async function runFixture({ repo }) {
  const base = mkdtempSync(join(tmpdir(), "m03-fixture-"));
  try {
    const systemDir = join(base, "system");
    const release = buildRelease({ sourceRoot: repo, systemDir, toolchain: join(repo, "node_modules") });
    const hash = hashTree(release.dir);
    const common = { owner: "owner", systemDir, releaseId: release.release_id };
    const results = {};
    const trees = {};
    const cases = [
      { name: "command", kind: "command", targets: ["cli"] },
      { name: "web", kind: "web", targets: ["web"] },
      { name: "multi", kind: "multi", targets: ["web", "ios", "android"] },
    ];
    for (const c of cases) {
      const root = join(base, c.name);
      const make = (where) => createProject({ ...common, kind: c.kind, slug: "demo", title: "Demo", targets: c.targets, root: where });
      make(root);
      const raw = treeHash(root, false);
      trees[c.name] = treeHash(root, true);
      make(root);
      const repeatSameRoot = treeHash(root, false) === raw ? "same" : "different";
      const other = join(base, `${c.name}-again`);
      make(other);
      const repeatOtherRoot = treeHash(other, true) === trees[c.name] ? "same" : "different";
      const record = await runStage({ root, stage: "create", trial: true, systemDir, releaseDir: release.dir, releaseId: release.release_id, hash });
      results[c.name] = {
        files: entries(root).filter((p) => !p.endsWith("/")),
        repeatSameRoot, repeatOtherRoot,
        superfluous: findSuperfluous(root, { targets: c.targets }),
        canonErrors: canonErrors({ root }),
        verdict: record.verdict,
        verdictErrors: record.results.flatMap((r) => r.errors),
      };
    }

    // add-target: multi without android, then android is added.
    const partial = join(base, "multi-partial");
    createProject({ ...common, kind: "multi", slug: "demo", title: "Demo", targets: ["web", "ios"], root: partial });
    const before = join(base, "multi-partial-before");
    copyTree(partial, before);
    addTarget({ root: partial, target: "android", systemDir });
    results.multi.addAndroid = diff(before, partial);
    results.multi.addAndroid.superfluous = findSuperfluous(partial, { targets: ["web", "ios", "android"] });
    trees["multi+android"] = treeHash(partial, true);
    results.multi.addAndroid.sameAsFromScratch = trees["multi+android"] === trees.multi;

    // negative: a UI branch of ios in a project that has no target ios; the canon has to name it.
    const lacking = join(base, "multi-no-ios");
    createProject({ ...common, kind: "multi", slug: "demo", title: "Demo", targets: ["web", "android"], root: lacking });
    mkdirSync(join(lacking, "src/slices/shared/place-object/ui/ios"), { recursive: true });
    writeFileSync(join(lacking, "src/slices/shared/place-object/ui/ios/PlaceView.swift"), "// not a target of this project\n");
    results.multi.negative = { errors: canonErrors({ root: lacking }).map((e) => e.replace(/p-[a-z0-9-]+-[0-9a-f]{6}/g, "<id>")) };

    return { text: report({ cases, results, trees, release }), trees, results };
  } finally {
    spawnSync("chmod", ["-R", "u+w", base]);
    rmSync(base, { recursive: true, force: true });
  }
}

function report({ cases, results, trees, release }) {
  const out = [`Сценарий M03-4: проверка генератора проектов (выпуск ${release.release_id}, QA, без подтверждения)`, ""];
  out.push("Уровень 1: дерево и границы — проверено");
  for (const c of cases) {
    const r = results[c.name];
    out.push(`  ${c.name} (${c.targets.join(", ")}): файлов ${r.files.length}, хеш дерева ${trees[c.name]}`,
      `    повтор в том же корне: ${r.repeatSameRoot === "same" ? "байт в байт тот же" : "РАЗЛИЧАЕТСЯ"}; второй корень: ${r.repeatOtherRoot === "same" ? "то же (кроме случайного ID)" : "РАЗЛИЧАЕТСЯ"}`,
      `    лишнее: ${r.superfluous.length ? r.superfluous.join("; ") : "нет"}; ошибки канона: ${r.canonErrors.length ? r.canonErrors.join("; ") : "нет"}`,
      `    canon-check --stage create --trial: ${r.verdict}${r.verdictErrors.length ? ` (${r.verdictErrors.join("; ")})` : ""}`);
  }
  const add = results.multi.addAndroid;
  out.push(`  multi без android + add-target android: новых ${add.created.length}, изменён ${add.changed.join(", ") || "ничего"}, удалено ${add.removed.length}; лишнее: ${add.superfluous.length ? add.superfluous.join("; ") : "нет"}; хеш ${add.sameAsFromScratch ? "равен" : "НЕ равен"} хешу создания сразу с тремя целями (${trees["multi+android"]})`);
  const multi = results.multi.files;
  out.push(`  multi: движок src/platform/engine (контракт, ядро, ресурсы, цели ${["web", "ios", "android"].filter((t) => multi.some((p) => p.startsWith(`src/platform/engine/targets/${t}/`))).join(", ")}, тесты) и срез place-object (ui: ${["web", "ios", "android"].filter((t) => multi.some((p) => p.startsWith(`src/slices/shared/place-object/ui/${t}/`))).join(", ")})`);
  out.push(`  негатив: ui/ios в проекте без цели ios — ${results.multi.negative.errors.length ? `канон отвечает: ${results.multi.negative.errors.join(" | ")}` : "канон молчит: canonErrors и boundaries не называют ветвь ui/ios без цели ios (находка для A: правило дерева не знает целей проекта)"}`, "");
  out.push("Уровень 2: нативная сборка — не проверено в этом сценарии: сборки сгенерированных проектов делала A, см. deliveries/M03/logs/generator-e2e-6415ceb.txt", "");
  out.push("Уровень 3: устройство — не проверено: ни iOS, ни Android не запускались");
  return `${out.join("\n")}\n`;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
  const { text } = await runFixture({ repo });
  const at = process.argv.indexOf("--log");
  if (at >= 0) writeFileSync(process.argv[at + 1], text); else process.stdout.write(text);
}
