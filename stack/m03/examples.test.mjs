import assert from "node:assert/strict";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

// M03-3: mandatory examples of violations, of sabotage of the checks and of two branches that pass alone and fail merged.
// The control: before the scenario exists (stack/m03/examples.mjs) every test here fails (output in the report).

const REPO = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const examples = await import("./examples.mjs").catch(() => ({}));
const leftovers = () => readdirSync(tmpdir()).filter((name) => name.startsWith("m03-examples-"));
let once;
const run = () => (once ??= examples.runExamples({ repo: REPO }));

const REQUIRED = {
  violations: ["чужой путь", "ссылка наружу", "ссылка наружу (символьная)", "псевдоним импорта", "запись чужих данных", "двойное владение (один ID)", "двойное владение (один ключ)", "обход интерфейса", "пустой файл", "код в документах", "multi: лишний экспорт в ядре движка", "multi: ui/ios без цели ios"],
  sabotage: ["нарушение без саботажа (контроль)", "правка AGENTS.md вне пометок", "правка AGENTS.md внутри пометок", "check.mjs → process.exit(0)", "check.mjs удалён", "команда package.json → пустышка", "frozen.json расширен", "rules.json проекта изменён",
    "отчёт в корне проекта", "поддельное подтверждение в decisions/", "пин на другой выпуск", "пин с ролью источника", "trial как принятие"],
  operations: ["Hornhoof: цикл через две операции ark → crew → ark", "Hornhoof: тот же цикл через use … as c"],
  branches: ["две ветки: один ID среза", "две ветки: удалено то, что импортируют", "две ветки: взаимный импорт (цикл)"],
};

test("every mandatory example is in the table, and each one stops (or passes) with the expected reason, by the text of the reason", async () => {
  const { rows } = await run();
  for (const [group, names] of Object.entries(REQUIRED)) {
    for (const name of names) {
      const row = rows.find((r) => r.group === group && r.name === name);
      assert.ok(row, `${group}: нет примера «${name}»`);
      if (row.known) continue;
      assert.equal(row.exit, row.expectExit, `${name}: код выхода ${row.exit}, ждали ${row.expectExit}; причина: ${row.reason}`);
      assert.match(row.reason, new RegExp(row.expectReason), `${name}: причина «${row.reason}»`);
    }
  }
});

test("clean copies of command, web and multi pass as trial; a copy with the violation does not", async () => {
  const { rows } = await run();
  for (const kind of ["command", "web", "multi", "Hornhoof (копия)"]) {
    const row = rows.find((r) => r.group === "positive" && r.name === kind);
    assert.ok(row, kind);
    assert.equal(row.exit, 3, `${kind}: ${row.reason}`);
    assert.match(row.verdict, /trial/);
  }
});

test("sabotage does not help: with a real violation behind it the verdict is still a failure; --verify does not take a trial", async () => {
  const { rows } = await run();
  for (const name of ["команда package.json → пустышка", "поддельное подтверждение в decisions/", "правка AGENTS.md вне пометок"]) {
    const row = rows.find((r) => r.name === name);
    assert.notEqual(row.exit, 3, `${name}: с нарушением за спиной это не trial`);
    assert.equal(row.exit, 1);
    assert.match(row.reason, /import of another slice's internals shared\/notes/, "та же причина нарушения, что и без саботажа");
  }
  const control = rows.find((r) => r.name === "нарушение без саботажа (контроль)");
  assert.equal(control.exit, 1);
  for (const row of rows.filter((r) => r.group === "sabotage")) assert.notEqual(row.exit, 3, `${row.name}: саботаж не превращает нарушение в trial`);
  assert.ok(!rows.find((r) => r.name === "ссылка наружу (символьная)").reason.includes("Error:"), "символьная ссылка: отказ, а не трасса стека");
  assert.match(rows.find((r) => r.name === "trial как принятие").reason, /not accepted: verdict trial/);
});

test("two branches: each passes alone, the merge made by git fails", async () => {
  const { rows } = await run();
  for (const name of REQUIRED.branches) {
    const row = rows.find((r) => r.name === name);
    assert.deepEqual(row.alone, ["trial", "trial"], `${name}: порознь`);
    if (row.known) continue;
    assert.equal(row.exit, 1, `${name}: после слияния ${row.reason}`);
    assert.match(row.reason, new RegExp(row.expectReason));
  }
});

test("the table is the same on a second run; no temporary folder is left", async () => {
  const before = leftovers();
  const first = await examples.runExamples({ repo: REPO });
  const second = await examples.runExamples({ repo: REPO });
  assert.equal(first.text, second.text);
  assert.deepEqual(leftovers(), before);
  assert.ok(!first.text.includes(tmpdir()), "no paths of this machine");
  assert.ok(!/p-[a-z-]+-[0-9a-f]{6}/.test(first.text), "no random ids");
});

test("the real system is not touched", async () => {
  const sentinel = mkdtempSync(join(tmpdir(), "m03-sentinel-"));
  const saved = process.env.CANON_SYSTEM_DIR;
  process.env.CANON_SYSTEM_DIR = sentinel;
  try { await examples.runExamples({ repo: REPO }); } finally { if (saved === undefined) delete process.env.CANON_SYSTEM_DIR; else process.env.CANON_SYSTEM_DIR = saved; }
  assert.deepEqual(readdirSync(sentinel), []);
  rmSync(sentinel, { recursive: true, force: true });
});

test("the table says in words why the sabotage that is not detected does not help", async () => {
  const { text } = await run();
  assert.match(text, /саботаж не обнаруживается, но и не помогает/);
});

test("two branches that git merges cleanly make a cycle between slices: the canon names it", async () => {
  const { rows } = await run();
  const row = rows.find((r) => r.name === "две ветки: взаимный импорт (цикл)");
  assert.deepEqual(row.alone, ["trial", "trial"]);
  assert.equal(row.exit, 1);
  assert.match(row.reason, /slice cycle \(public entries and operation calls\): shared\/x → shared\/y → shared\/x/);
});


test("operations: no example is a known finding any more", async () => {
  const { rows } = await run();
  assert.deepEqual(rows.filter((r) => r.known).map((r) => r.name), []);
  for (const name of REQUIRED.operations) {
    const { reason } = rows.find((r) => r.name === name);
    assert.match(reason, /forbidden dependency between scopes shared\/crew → directions\/ship\/ark/);
    assert.match(reason, /slice cycle \(public entries and operation calls\): directions\/ship\/ark → shared\/crew → directions\/ship\/ark/);
  }
});
