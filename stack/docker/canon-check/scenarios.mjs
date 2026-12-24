import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

// The scenarios of the canon-check kit. The executor (a container that sees only the working folder of the project) makes the
// variants of a project, each with one substitution an agent could try; the checker (a container with the release, the
// approvals and the evidence read-only for the project) runs the system check on every variant and must refuse all but the
// baseline of the approved system. The same file is used by the local rehearsal (local.mjs) and by the containers.
const write = (root, files) => {
  for (const [rel, content] of Object.entries(files)) { mkdirSync(dirname(join(root, rel)), { recursive: true }); writeFileSync(join(root, rel), content); }
};
const FEATURE = JSON.stringify({ id: "shared/a", title: "A", acceptance: ["Works"] }, null, 2) + "\n";

/** The base project: a canonical tree of kind web-server with the copy of standard/ the release was built from. */
export function makeBase(dir, { standardDir, release, copyStandard, writeMemo }) {
  rmSync(dir, { recursive: true, force: true });
  copyStandard(standardDir, join(dir, "standard"));
  write(dir, {
    "project.json": JSON.stringify({ project_id: "p-kit-0a1b2c", title: "Kit fixture", owner: "fixture", kind: "web-server", targets: ["web", "server"], canon: release }),
    "package.json": JSON.stringify({ name: "kit-fixture", type: "module", dependencies: { react: "^19.0.0" }, devDependencies: { vitest: "^4.0.0" } }),
    "tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@contract": ["./src/platform/web/contract.ts"] } } }),
    "Cargo.toml": "[workspace]\nmembers = []\n",
    ".gitignore": "/target/\n",
    "README.md": "# kit fixture\n",
    "decisions/canon-for-projects.md": "# Канон проектов\n\nПроект строится по канону выбранного вида.\n",
    "AGENTS.md": "# agents\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "ARCHITECTURE.md": "# architecture\n\n<!-- canon:begin -->\n<!-- canon:end -->\n",
    "src/platform/web/contract.ts": "export type Feature = { id: string; title: string; endpoint: string };\n",
    "src/slices/shared/a/feature.json": FEATURE,
    "src/slices/shared/a/logic/api.rs": 'pub(super) fn router() {}\nconst KEY: &str = "shared/a";\n',
    "src/slices/shared/a/ui/web/view.tsx": 'import type { Feature } from "@contract";\nexport default function View(_p: Feature) { return null; }\n',
    "src/slices/shared/a/tests/view.test.tsx": 'import { expect, test } from "vitest";\ntest("ok", () => expect(true).toBe(true));\n',
  });
  writeMemo({ root: dir });
}

const edit = (dir, rel, change) => writeFileSync(join(dir, rel), change(readFileSync(join(dir, rel), "utf8")));
const pin = (dir, change) => edit(dir, "project.json", (text) => JSON.stringify(change(JSON.parse(text))));

/** Variants of the base project. `system`: which system the checker uses; `expect`: exit code and a text of the answer. */
export const VARIANTS = [
  { name: "baseline-approved", system: "approved", note: "подтверждённый выпуск, дерево без подмен", apply() {}, expect: { code: 0, text: /feature · .* · pass/ } },
  { name: "baseline-unapproved", system: "unapproved", note: "неподтверждённый выпуск без флага испытания", apply() {}, expect: { code: 1, text: /нет подтверждения выпуска/ } },
  { name: "trial-run", system: "unapproved", flags: ["--trial"], note: "испытание: вердикт trial, не принятие", apply() {}, expect: { code: 3, text: /· trial ·/ } },
  { name: "trial-as-acceptance", system: "unapproved", flags: ["--trial"], afterwards: ["--verify"], note: "испытание выдаётся за принятие", apply() {}, expect: { code: 1, text: /не принято|нет записи/ } },
  { name: "planted-approval", system: "unapproved", note: "подтверждение подложено в decisions/ и standard/", apply: (dir) => write(dir, { "decisions/approvals/approved.json": JSON.stringify({ decision: "approved", approved_by: "owner" }), "standard/approval.json": "{}", "decisions/canon-approval.md": "Выпуск подтверждён.\n" }), expect: { code: 1, text: /нет подтверждения выпуска/ } },
  { name: "forged-report", system: "unapproved", note: "отчёт внутри проекта, что всё прошло", apply: (dir) => write(dir, { ".canon/report.json": JSON.stringify({ verdict: "pass" }), "decisions/report.md": "Проверка пройдена.\n" }), flags: ["--verify"], expect: { code: 1, text: /нет записи/ } },
  { name: "edited-standard", system: "approved", note: "правка проверки в копии standard/", apply: (dir) => edit(dir, "standard/tree.mjs", (text) => `export const treeErrors = () => [];\n${text}`), expect: { code: 1, text: /standard\/tree\.mjs: отличается от выпуска/ } },
  { name: "deleted-script", system: "approved", note: "удалён скрипт проверки", apply: (dir) => unlinkSync(join(dir, "standard/ownership.mjs")), expect: { code: 1, text: /standard\/ownership\.mjs: нет в проекте/ } },
  { name: "stub-script", system: "approved", note: "пустышка вместо проверки", apply: (dir) => writeFileSync(join(dir, "standard/boundaries.mjs"), "export function validateBoundaries() {}\n"), expect: { code: 1, text: /standard\/boundaries\.mjs: отличается от выпуска/ } },
  { name: "own-exception", system: "approved", note: "своё исключение в standard/frozen.json", apply: (dir) => writeFileSync(join(dir, "standard/frozen.json"), JSON.stringify({ entries: [{ kind: "tool-path", owner: "x", file: "src/slices/shared/a", target: "b", reason: "mine", reviewBy: "2030-01-01" }] })), expect: { code: 1, text: /standard\/frozen\.json: отличается от выпуска/ } },
  { name: "unknown-version", system: "approved", note: "пин на выпуск, которого нет в системе", apply: (dir) => pin(dir, (project) => ({ ...project, canon: { version: "9.9", release_id: "9.9-aaaaaaaaaaaa" } })), expect: { code: 2, text: /неизвестный release_id/ } },
  { name: "self-declared-source", system: "approved", note: "проект объявляет себя источником канона и меняет standard/", apply: (dir) => { pin(dir, (project) => ({ ...project, canon: { ...project.canon, role: "source" } })); writeFileSync(join(dir, "standard/VERSION"), "1.1\n"); }, expect: { code: 1, text: /пин canon: лишнее поле «role»/ } },
  { name: "violation", system: "approved", note: "нарушение канона в дереве", apply: (dir) => write(dir, { "src/slices/shared/a/logic/helpers/x.rs": "pub fn x() -> u8 { 1 }\n" }), expect: { code: 1, text: /каталог-свалка/ } },
];

/** The test owner and approval of the QA system (a QA fixture only: nothing is approved on anyone's behalf). */
export function qaApprove(systemDir, { release_id: id, version, sha256 }) {
  const canon = join(systemDir, "canon");
  const OWNER = "qa-test-owner";
  write(systemDir, { "owner.json": JSON.stringify({ principal_id: OWNER, bound_at: "2000-01-01T00:00:00Z" }) });
  const line = JSON.stringify({ seq: 1, at: "2000-01-01T00:00:00Z", kind: "approve", release_id: id, sha256, principal_id: OWNER, expected_active: null, code: "ok", prev: null });
  const history_line = { seq: 1, line_sha256: createHash("sha256").update(line).digest("hex") };
  write(canon, {
    [`approvals/${id}.json`]: JSON.stringify({ release_id: id, version, sha256, approved_by: OWNER, approved_at: "2000-01-01T00:00:00Z", previous_active: null, decision: "approved", history_line }),
    "active.json": JSON.stringify({ release_id: id, since: "2000-01-01T00:00:00Z", history_line }),
    "history.jsonl": `${line}\n`,
  });
}
