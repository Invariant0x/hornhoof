import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { runRestore } from "./restore.mjs";
import { verify } from "./restore-verify.mjs";

// M03-6: the scenario of restoring work without the chat. The control: before restore.mjs and restore-verify.mjs there is
// nothing to import and every test fails; before access.json is in the root list the feature check of marketing fails.

const REPO = fileURLToPath(new URL("../..", import.meta.url));
const leftovers = () => readdirSync(tmpdir()).filter((name) => name.startsWith("m03-restore-"));

const perfect = (truth) => ({
  project_id: truth.project_id,
  decision: { editions: truth.decision.editions, changed: truth.decision.changed, by: truth.decision.by, previous_status: "superseded", sources: [`decisions/${truth.decision.by}.md`], why: "Скидка поднята до 15 % и добавлена бесплатная диагностика" },
  materials: truth.materials.map(({ path, sha256 }) => ({ path, sha256 })),
  continue: truth.continue,
  rejected: { ...truth.rejected },
  reconciled: truth.reconciled,
});

test("the scenario: three projects, two runs by hand, one decision changed, then repositories of their own", () => {
  const before = leftovers().length;
  const { text, truth } = runRestore({ repo: REPO });
  assert.match(text, /разработка: .*примерных кампаний нет · create: trial/);
  assert.match(text, /маркетинг: .*примерных кампаний нет · create: trial/);
  assert.match(text, /продажи: .*примерных кампаний нет · create: trial/);
  assert.match(text, /history check: код 0/);
  for (const name of ["разработка", "маркетинг", "продажи"]) assert.match(text, new RegExp(`feature ${name}: trial`), `${name} in the shared repository:\n${text}`);
  for (const name of ["разработка", "маркетинг", "продажи"]) assert.match(text, new RegExp(`- ${name}: project_id тот же .*feature: trial`), `${name} in its own repository:\n${text}`);
  assert.match(text, /чужих \(разработка, продажи\) нет: true/);
  assert.match(text, /history check \(отдельный\): код 0/);
  assert.match(text, /d-003 \(отклонено\) в approved\/: нет/);
  assert.match(text, /отправок наружу: 0/);
  assert.equal(truth.decision.by, "d-002");
  assert.equal(leftovers().length, before, "the temporary folder is removed");
});

test("the move to a repository of its own keeps links, rights and history; the index is rebuilt from nothing", () => {
  const { text } = runRestore({ repo: REPO });
  assert.match(text, /происхождение: дерево проекта в отдельном репозитории совпадает с projects\/p-outreach-<id> общего: да/);
  assert.match(text, /ссылки и идентификаторы \(вид владельца\) те же, что в общем: да · записей 14/);
  assert.match(text, /индекс с нуля \(\.history удалён\): вид владельца совпал с общим: да · записей 14; на диск пишется только общедоступное: записей 0, совпал с общим: да/);
  assert.match(text, /чужому \(outsider\): записей 0 · project_id скрыт · в поиске ни одного ID и заголовка/);
  assert.match(text, /повтор внешнего действия без сверки: код 1 · unreconciled-external/);
});

test("backup and restore: a full restore counts, a restore that lost the access does not", () => {
  const { text } = runRestore({ repo: REPO });
  assert.match(text, /## 4\. Резервная копия и восстановление/);
  assert.match(text, /полное восстановление из резервной копии: засчитано · history check 0 · агенту видно 14 из 14 · материалы: 3 из 3 по sha256 · внешние: 1 из 1/);
  assert.match(text, /восстановление без access\.json: НЕ засчитано · агенту видно 0 из 14 \(потеря доступа\)/);
  assert.match(text, /восстановление без хранилища материалов: НЕ засчитано · history check 1 · lost-material/);
  assert.match(text, /восстановление с подменённым материалом: НЕ засчитано · history check 1 · changed-material/);
});

test("a large material lives outside the repository and is checked by link, version and sha256", () => {
  const { text } = runRestore({ repo: REPO });
  assert.match(text, /крупный материал вне репозитория \(store:campaign-001\/brief-video\.txt@v1\): history check --store: код 0/);
  assert.match(text, /без --store: внешние материалы не проверены: 1/);
});

test("the scenario is reproducible: two runs give the same text", () => {
  assert.equal(runRestore({ repo: REPO }).text, runRestore({ repo: REPO }).text);
});

test("the check of an answer: a full answer passes, every wrong point is named", () => {
  const { truth } = runRestore({ repo: REPO });
  assert.equal(verify(truth, perfect(truth)).ok, true);
  const wrong = [
    ["only the new edition", (a) => { a.decision.editions = ["d-002"]; }, /обе редакции/],
    ["the old edition deleted", (a) => { a.decision.previous_status = "deleted"; }, /не удалена/],
    ["no source", (a) => { a.decision.sources = []; }, /источник/],
    ["a material with another hash", (a) => { a.materials[0].sha256 = "0".repeat(64); }, /материал восстановлен/],
    ["the rejected draft called approved", (a) => { a.rejected.state = "approved"; a.rejected.in_approved = true; }, /отклонённый черновик/],
    ["a wrong point to continue", (a) => { a.continue = { run: "campaign-001", draft: "x", state: "draft" }; }, /точка продолжения/],
    ["the attempt not reconciled", (a) => { a.reconciled = {}; }, /сверена/],
  ];
  for (const [name, spoil, pattern] of wrong) {
    const answer = structuredClone(perfect(truth));
    spoil(answer);
    const result = verify(truth, answer);
    assert.equal(result.ok, false, name);
    assert.ok(result.lines.some((line) => line.startsWith("FAIL") && pattern.test(line)), `${name}: ${result.lines.join("\n")}`);
  }
});
