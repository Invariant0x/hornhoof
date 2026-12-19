import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { rulesFor } from "./canon/rules.mjs";
import { assertIterationRunnable, pathWithinScope, recordAttempt } from "./iterations.mjs";
import { directory, discover } from "./slices.mjs";

// A new slice has one place, given by the rules (src/slices/<name>). The public ID keeps the scope (workspace/<name>, worlds/<world>/<name>).
const target = (id) => directory(id); // validates the ID and names the one place of a slice (rules.json: slices.root)

const nonempty = value => typeof value === "string" && value.trim();
function plan(tasks) {
  if (!Array.isArray(tasks) || !tasks.length) throw new Error("Нужен непустой массив задач");
  const pending = new Map();
  for (const task of tasks) {
    const { id, title, acceptance, after = [] } = task;
    const path = target(id);
    if (pending.has(id) || existsSync(path) || discover().includes(id) ||
        [...pending.values()].some(other => other.path === path)) throw new Error(`Срез уже существует: ${id}`);
    if (!nonempty(title) || !Array.isArray(acceptance) || !acceptance.length ||
        !acceptance.every(nonempty) || !Array.isArray(after) ||
        Object.keys(task).some(k => !["id", "title", "acceptance", "after"].includes(k))) {
      throw new Error(`Проверьте поля id, title, acceptance и after у ${id}`);
    }
    pending.set(id, { id, title, acceptance, after, path });
  }

  const waves = [];
  const done = new Set();
  while (pending.size) {
    const wave = [...pending.values()].filter(t => t.after.every(id => done.has(id)));
    if (!wave.length) throw new Error(`Цикл или неизвестная зависимость: ${[...pending.keys()]}`);
    waves.push(wave);
    for (const { id } of wave) {
      done.add(id);
      pending.delete(id);
    }
  }
  return waves;
}

function create({ id, title, acceptance, path }) {
  mkdirSync(dirname(path), { recursive: true });
  mkdirSync(path); // Never overwrite an existing slice, even during concurrent creation.
  for (const file of rulesFor(".").slice.template) {
    mkdirSync(dirname(`${path}/${file}`), { recursive: true });
    copyFileSync(new URL(`./template/${file}`, import.meta.url), `${path}/${file}`);
  }
  writeFileSync(`${path}/feature.json`, JSON.stringify({ id, title, acceptance }, null, 2) + "\n");
}

const FEATURE_ACTIONS = new Set(["add", "plan", "apply", "list", "project"]);

function stripIterationFlag(argv) {
  let iterationId = process.env.HORNHOOF_ITERATION || null;
  const cleaned = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--iteration") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-") || FEATURE_ACTIONS.has(next)) {
        throw new Error("Флаг --iteration требует явный идентификатор итерации (не имя команды)");
      }
      iterationId = argv[++i];
    } else cleaned.push(argv[i]);
  }
  return { iterationId, cleaned };
}

try {
  const { iterationId, cleaned } = stripIterationFlag(process.argv.slice(2));
  const [action, arg, ...rest] = cleaned;
  if (action === "project") {
    const run = spawnSync(process.execPath, [fileURLToPath(new URL("./project.mjs", import.meta.url)), arg, ...rest], { stdio: "inherit" });
    process.exitCode = run.status ?? 1;
  } else if (action === "list") {
    for (const id of discover()) console.log(id);
  } else {
    let tasks;
    if (action === "add" && arg) {
      tasks = [{ id: arg, title: rest.join(" ") || arg.split("/").at(-1),
        acceptance: ["Экран получает корректный ответ своего API."] }];
    } else if (["plan", "apply"].includes(action) && arg && !rest.length) {
      tasks = JSON.parse(readFileSync(arg === "-" ? 0 : arg, "utf8"));
    } else {
      throw new Error("npm run feature -- add <id> [title] | project create|add-target … | list | plan <file> | apply <file>");
    }
    const waves = plan(tasks);
    let blocked = false;
    const touchedPaths = waves.flat().map((task) => task.path);
    if (action !== "plan" && iterationId) {
      const gate = assertIterationRunnable(iterationId);
      if (!gate.ok) {
        console.error(`Отказ по итерации «${iterationId}»: ${gate.reason}`);
        process.exitCode = gate.exitCode;
        blocked = true;
      } else {
        const outOfScope = touchedPaths.filter((p) => !pathWithinScope(p, gate.iteration.scope));
        if (outOfScope.length) {
          const rec = recordAttempt(iterationId, {
            command: `feature ${action} ${touchedPaths.join(",")}`,
            checkPassed: false,
            countsAsVerification: false,
            touchedPaths,
          });
          console.error(`Остановка итерации «${iterationId}»: ${rec.errors.join("\n")}`);
          process.exitCode = rec.exitCode;
          blocked = true;
        }
      }
    }
    if (!blocked) {
      for (const [index, wave] of waves.entries()) {
        console.log(`Этап ${index + 1} · параллельно: ${wave.length}`);
        for (const task of wave) {
          if (action !== "plan") create(task);
          console.log(`  ${task.title} → ${task.path}\n  npm run check -- ${task.id}`);
        }
      }
      if (action !== "plan" && iterationId) {
        const rec = recordAttempt(iterationId, {
          command: `feature ${action} ${touchedPaths.join(",")}`,
          checkPassed: false,
          countsAsVerification: false,
          progressImproved: true,
          touchedPaths,
        });
        if (!rec.ok) {
          console.error(`Остановка итерации «${iterationId}»: ${rec.errors.join("\n")}`);
          process.exitCode = rec.exitCode;
        }
      }
    }
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
