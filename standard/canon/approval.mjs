import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { sha256 } from "./launcher.mjs";

// What the system recorded about a release, read with suspicion: owner.json, approvals/, active.json and history.jsonl
// (every line a link of the chain: `prev` is the sha256 of the previous line as written, null for the first).
const KINDS = new Set(["approve", "decline", "refuse"]);
const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));

/** `{ entries, errors }` of canon/history.jsonl; a missing file is an empty history. */
export function verifyHistory(systemDir) {
  const file = join(systemDir, "canon/history.jsonl");
  if (!existsSync(file)) return { entries: [], errors: [] };
  const rows = readFileSync(file, "utf8").split("\n").filter(Boolean);
  const entries = [];
  const errors = [];
  rows.forEach((row, index) => {
    const at = `canon/history.jsonl:${index + 1}`;
    let entry;
    try { entry = JSON.parse(row); } catch { errors.push(`${at}: not JSON`); return; }
    if (entry.seq !== index + 1) errors.push(`${at}: seq ${entry.seq}, expected ${index + 1} (broken chain)`);
    const expected = index ? sha256(rows[index - 1]) : null;
    if (entry.prev !== expected) errors.push(`${at}: prev does not match the hash of the previous line (line outside the chain)`);
    if (!KINDS.has(entry.kind)) errors.push(`${at}: unknown kind "${entry.kind}"`);
    entries.push(entry);
  });
  return { entries, errors, rows };
}

/** The record names the line of the chain it was written with (`history_line: {seq, line_sha256}`); a history cut at the tail or rewritten no longer has that line. */
export function anchorError(rows, line, what) {
  if (!line || !Number.isInteger(line.seq) || typeof line.line_sha256 !== "string") return `${what}: no history_line {seq, line_sha256}`;
  if (line.seq < 1 || line.seq > rows.length) return `${what}: history_truncated: line ${line.seq} is not in history.jsonl (${rows.length} lines)`;
  return sha256(rows[line.seq - 1]) === line.line_sha256 ? null : `${what}: history_truncated: line ${line.seq} of history.jsonl is not the one recorded in the approval`;
}

/** `{ approved, errors }`: errors are integrity errors (refuse even with --trial); `approved` is false without errors when there is simply no approval. */
export function approvalStatus(systemDir, releaseId, hash) {
  const { entries, errors, rows } = verifyHistory(systemDir);
  const canon = join(systemDir, "canon");
  const approvalFile = join(canon, "approvals", `${releaseId}.json`);
  const active = join(canon, "active.json");
  if (existsSync(active)) {
    try {
      const { release_id: activeId, history_line: activeLine } = readJson(active);
      const anchor = anchorError(rows, activeLine, "canon/active.json");
      if (anchor) errors.push(anchor);
      if (typeof activeId !== "string" || !existsSync(join(canon, "approvals", `${activeId}.json`))) errors.push(`canon/active.json: active release ${activeId} is unapproved: no approval in approvals/`);
    } catch { errors.push("canon/active.json: cannot be read"); }
  }
  const declines = join(canon, "declines");
  if (existsSync(declines)) for (const name of readdirSync(declines).filter((n) => n.endsWith(".json"))) {
    try {
      const anchor = anchorError(rows, readJson(join(declines, name)).history_line, `canon/declines/${name}`);
      if (anchor) errors.push(anchor);
    } catch { errors.push(`canon/declines/${name}: cannot be read`); }
  }
  if (!existsSync(approvalFile)) return { approved: false, errors };
  let record;
  try { record = readJson(approvalFile); } catch { return { approved: false, errors: [...errors, `canon/approvals/${releaseId}.json: cannot be read`] }; }
  const bad = (message) => errors.push(`canon/approvals/${releaseId}.json: ${message}`);
  if (record.release_id !== releaseId) bad("release_id does not match the file name");
  if (record.decision !== "approved") bad("decision is not \"approved\"");
  if (record.sha256 !== hash) bad("the approval belongs to other content (sha256 does not match the recomputed hash of the release)");
  if (typeof record.approved_by !== "string" || !record.approved_by) bad("no approved_by");
  const ownerFile = join(systemDir, "owner.json");
  let owner = null;
  try { owner = readJson(ownerFile).principal_id; } catch { /* reported below */ }
  if (!owner) bad("no owner.json: the system owner is not bound");
  else if (record.approved_by !== owner) bad(`approved_by ${record.approved_by} is not the system owner`);
  const anchor = anchorError(rows, record.history_line, `canon/approvals/${releaseId}.json`);
  if (anchor) errors.push(anchor);
  if (!entries.some((entry) => entry.kind === "approve" && entry.release_id === releaseId && entry.sha256 === hash)) bad("history.jsonl has no approve line for this release and hash");
  return { approved: errors.length === 0, errors };
}

/** The projects the system names as sources of the canon (<system>/canon/sources.json: `{ "project_ids": [...] }`, written on the machine, like owner.json). */
export function sourceProjects(systemDir) {
  const file = join(systemDir, "canon/sources.json");
  if (!existsSync(file)) return { ids: [], errors: [] };
  try {
    const { project_ids: ids } = readJson(file);
    if (Array.isArray(ids) && ids.every((id) => typeof id === "string")) return { ids, errors: [] };
  } catch { /* reported below */ }
  return { ids: [], errors: ["canon/sources.json: expected {\"project_ids\": [\"p-…\"]}"] };
}
