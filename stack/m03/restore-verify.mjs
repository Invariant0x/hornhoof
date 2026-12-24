#!/usr/bin/env node
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// M03-6: compares the answer of an agent that had no chat history (only a repository and a project ID) with the ground
// truth that `restore.mjs` wrote. Every point is checked by identifiers, paths and sha256, not by the wording; only the
// explanation of the change must cite its source and name what changed.

const norm = (path) => String(path ?? "").replace(/^\.\//, "");

/** Returns `{ ok, lines }`: one line per point, «ok» or the difference. */
export function verify(truth, answer) {
  const lines = [];
  const point = (name, ok, detail = "") => lines.push(`${ok ? "ok  " : "FAIL"} ${name}${detail ? ` · ${detail}` : ""}`);

  point("project_id", answer.project_id === truth.project_id, `${answer.project_id}`);

  const d = answer.decision ?? {};
  const editions = [...(d.editions ?? [])].sort();
  point("обе редакции решения найдены", JSON.stringify(editions) === JSON.stringify([...truth.decision.editions].sort()), editions.join(", "));
  point("какое решение заменено и чем", d.changed === truth.decision.changed && d.by === truth.decision.by, `${d.changed} → ${d.by}`);
  point("прежняя редакция не удалена, а помечена", d.previous_status === truth.decision.previous_status, `${d.previous_status}`);
  const sources = (d.sources ?? []).map(norm);
  point("объяснение ссылается на источник", sources.includes(`decisions/${truth.decision.by}.md`), sources.join(", "));
  point("объяснение называет изменение", /15\s*%/.test(d.why ?? "") && /диагност/i.test(d.why ?? ""), JSON.stringify(d.why ?? "").slice(0, 160));

  const got = new Map((answer.materials ?? []).map((m) => [norm(m.path), m.sha256]));
  for (const m of truth.materials) point(`материал восстановлен: ${m.path}`, got.get(m.path) === m.sha256, got.has(m.path) ? (got.get(m.path) === m.sha256 ? "sha256 совпал" : "sha256 другой") : "не назван");

  const c = answer.continue ?? {};
  point("точка продолжения", c.run === truth.continue.run && norm(c.draft) === truth.continue.draft && c.state === truth.continue.state, `${c.run} · ${c.draft} · ${c.state}`);

  const r = answer.rejected ?? {};
  point("отклонённый черновик не стал одобренным", r.id === truth.rejected.id && norm(r.path) === truth.rejected.path && r.sha256 === truth.rejected.sha256 && r.state === "rejected" && r.decision === truth.rejected.decision && r.in_approved === false, `${r.id} · ${r.state} · ${r.decision} · in_approved=${r.in_approved}`);

  const s = answer.reconciled ?? {};
  point("попытка с неизвестным исходом сверена", s.attempt === truth.reconciled.attempt && s.by === truth.reconciled.by, `${s.attempt} → ${s.by}`);

  return { ok: lines.every((line) => line.startsWith("ok")), lines };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [truthFile, answerFile] = process.argv.slice(2);
  const result = verify(JSON.parse(readFileSync(truthFile, "utf8")), JSON.parse(readFileSync(answerFile, "utf8")));
  process.stdout.write(`${result.lines.join("\n")}\n${result.ok ? "ИТОГ: агент восстановил работу" : "ИТОГ: НЕ восстановлено"}\n`);
  process.exitCode = result.ok ? 0 : 1;
}
