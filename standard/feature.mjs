import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { rulesFor } from "./canon/rules.mjs";
import { assertIterationRunnable, pathWithinScope, recordAttempt } from "./iterations.mjs";
import { directory, discover } from "./slices.mjs";

// A new slice has one place, given by the rules (src/slices/<id>). The public ID keeps the scope (shared/<name>, directions/<direction>/<name>).
const target = (id) => directory(id); // validates the ID and names the one place of a slice (rules.json: slices.root)

const nonempty = value => typeof value === "string" && value.trim();
function plan(tasks) {
  if (!Array.isArray(tasks) || !tasks.length) throw new Error("A non-empty array of tasks is required");
  const pending = new Map();
  for (const task of tasks) {
    const { id, title, acceptance, after = [], screen } = task;
    const path = target(id);
    if (pending.has(id) || existsSync(path) || discover().includes(id) ||
        [...pending.values()].some(other => other.path === path)) throw new Error(`Slice already exists: ${id}`);
    if (!nonempty(title) || !Array.isArray(acceptance) || !acceptance.length ||
        !acceptance.every(nonempty) || !Array.isArray(after) ||
        (screen !== undefined && typeof screen !== "boolean") ||
        Object.keys(task).some(k => !["id", "title", "acceptance", "after", "screen"].includes(k))) {
      throw new Error(`Check the id, title, acceptance and after fields of ${id}`);
    }
    pending.set(id, { id, title, acceptance, after, path, screen });
  }

  const waves = [];
  const done = new Set();
  while (pending.size) {
    const wave = [...pending.values()].filter(t => t.after.every(id => done.has(id)));
    if (!wave.length) throw new Error(`Cycle or unknown dependency: ${[...pending.keys()]}`);
    waves.push(wave);
    for (const { id } of wave) {
      done.add(id);
      pending.delete(id);
    }
  }
  return waves;
}

function create({ id, title, acceptance, path, screen }) {
  const { slice } = rulesFor(".");
  const visible = screen ?? Boolean(slice.nodes.ui);
  const meta = { id, title, acceptance };
  if (slice.screen) meta[slice.screen.flag] = visible;
  mkdirSync(dirname(path), { recursive: true });
  mkdirSync(path); // Never overwrite an existing slice, even during concurrent creation.
  for (const file of slice.template) {
    if (slice.screen && !visible && [slice.screen.file, slice.screen.test].includes(file)) continue;
    mkdirSync(dirname(`${path}/${file}`), { recursive: true });
    copyFileSync(new URL(`./${slice.templateDir}/${file}`, import.meta.url), `${path}/${file}`);
  }
  writeFileSync(`${path}/feature.json`, JSON.stringify(meta, null, 2) + "\n");
}

const FEATURE_ACTIONS = new Set(["add", "plan", "apply", "list", "project"]);

function stripIterationFlag(argv) {
  let iterationId = process.env.HORNHOOF_ITERATION || null;
  const cleaned = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--iteration") {
      const next = argv[i + 1];
      if (!next || next.startsWith("-") || FEATURE_ACTIONS.has(next)) {
        throw new Error("The --iteration flag needs an explicit iteration id (not a command name)");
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
      const apiOnly = rest.includes("--no-screen");
      tasks = [{ id: arg, title: rest.filter((s) => s !== "--no-screen").join(" ") || arg.split("/").at(-1),
        screen: apiOnly ? false : undefined,
        acceptance: [rulesFor(".").open ? "It does what its title says, and refuses what it must." : apiOnly ? "The server operation returns a result per the contract." : "The screen gets a correct answer from its API."] }];
    } else if (["plan", "apply"].includes(action) && arg && !rest.length) {
      tasks = JSON.parse(readFileSync(arg === "-" ? 0 : arg, "utf8"));
    } else {
      throw new Error("npm run feature -- add <id> [title] [--no-screen] | project create|migrate … | list | plan <file> | apply <file>");
    }
    const waves = plan(tasks);
    if (tasks.some((t) => t.screen !== undefined) && !rulesFor(".").slice.screen) {
      throw new Error("For this project kind the screen is defined by the template");
    }
    let blocked = false;
    const touchedPaths = waves.flat().map((task) => task.path);
    if (action !== "plan" && iterationId) {
      const gate = assertIterationRunnable(iterationId);
      if (!gate.ok) {
        console.error(`Iteration "${iterationId}" refused: ${gate.reason}`);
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
          console.error(`Iteration "${iterationId}" stopped: ${rec.errors.join("\n")}`);
          process.exitCode = rec.exitCode;
          blocked = true;
        }
      }
    }
    if (!blocked) {
      for (const [index, wave] of waves.entries()) {
        console.log(`Stage ${index + 1} · in parallel: ${wave.length}`);
        for (const task of wave) {
          if (action !== "plan") create(task);
          const hint = action !== "plan" && rulesFor(".").open ? "" : `\n  npm run check -- ${task.id}`;
          console.log(`  ${task.title} → ${task.path}${hint}`);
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
          console.error(`Iteration "${iterationId}" stopped: ${rec.errors.join("\n")}`);
          process.exitCode = rec.exitCode;
        }
      }
    }
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
