import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { parseUses, rustTestSpans, tokenizeRust } from "./rust.mjs";
import { loadFrozen } from "./frozen.mjs";
import { rulesFor, sliceLayout } from "./canon/rules.mjs";
import { discover, directory } from "./slices.mjs";

// A slice may write only records and storage paths bound to its own public ID. Reading is not limited.
// Owner-binding APIs, path writers, raw store types and reserved names come solely from standard/canon/rules.json.

const AMBIGUOUS = Symbol("ambiguous");

function rustFiles(dir) {
  const files = [];
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== "target") files.push(...rustFiles(full));
    } else if (entry.name.endsWith(".rs")) files.push(full);
  }
  return files;
}

function fileConstants(file) {
  const values = new Map();
  const tokens = tokenizeRust(readFileSync(file, "utf8"));
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i].type !== "ident" || tokens[i].value !== "const" || tokens[i].raw) continue;
    const nameTok = tokens[i + 1];
    if (nameTok?.type !== "ident") continue;
    let eq = -1;
    let semi = -1;
    for (let k = i + 2; k < tokens.length && k < i + 24; k++) {
      if (tokens[k].type === "punct" && tokens[k].value === ";") { semi = k; break; }
      if (tokens[k].type === "punct" && tokens[k].value === "=" && eq < 0) eq = k;
    }
    if (eq >= 0 && semi === eq + 2 && tokens[eq + 1]?.type === "string") {
      const val = tokens[eq + 1].value;
      const prev = values.get(nameTok.value);
      if (prev !== undefined && prev !== val) values.set(nameTok.value, AMBIGUOUS);
      else values.set(nameTok.value, val);
    }
  }
  return values;
}

function sliceConstants(files) {
  const perFile = new Map();
  const shared = new Map();
  for (const file of files) {
    const local = fileConstants(file);
    perFile.set(file, local);
    for (const [k, v] of local) {
      if (!shared.has(k)) shared.set(k, v);
      else if (shared.get(k) !== v) shared.set(k, AMBIGUOUS);
    }
  }
  return { perFile, shared };
}

function mergedConstants(shared, local) {
  const out = new Map();
  for (const [k, v] of shared) if (v !== AMBIGUOUS) out.set(k, v);
  for (const [k, v] of local) {
    if (v === AMBIGUOUS) out.delete(k);
    else out.set(k, v);
  }
  return out;
}

function callArgs(tokens, openIdx) {
  const args = [];
  let depth = 0;
  let current = [];
  for (let i = openIdx + 1; i < tokens.length; i++) {
    const tok = tokens[i];
    if (tok.type === "punct" && (tok.value === "(" || tok.value === "[" || tok.value === "{")) {
      depth++;
      current.push(tok);
      continue;
    }
    if (tok.type === "punct" && (tok.value === ")" || tok.value === "]" || tok.value === "}")) {
      if (depth === 0 && tok.value === ")") {
        if (current.length) args.push(current);
        return args;
      }
      if (depth > 0) depth--;
      current.push(tok);
      continue;
    }
    if (depth === 0 && tok.type === "punct" && tok.value === ",") {
      args.push(current);
      current = [];
      continue;
    }
    current.push(tok);
  }
  return args;
}

function unwrapParens(argTokens) {
  let slice = argTokens;
  while (slice.length >= 2 && slice[0].type === "punct" && slice[0].value === "(" && slice[slice.length - 1].type === "punct" && slice[slice.length - 1].value === ")") {
    let depth = 0;
    let wrapsAll = true;
    for (let i = 0; i < slice.length - 1; i++) {
      if (slice[i].type === "punct" && slice[i].value === "(") depth++;
      else if (slice[i].type === "punct" && slice[i].value === ")") {
        depth--;
        if (depth === 0) { wrapsAll = false; break; }
      }
    }
    if (!wrapsAll) break;
    slice = slice.slice(1, -1);
  }
  return slice;
}

function literalOrConst(argTokens, known, allowRef = false) {
  if (!argTokens?.length) return null;
  let slice = unwrapParens(argTokens);
  if (allowRef && slice[0]?.type === "punct" && slice[0].value === "&") {
    slice = slice.slice(1);
    if (slice[0]?.type === "ident" && slice[0].value === "mut" && !slice[0].raw) slice = slice.slice(1);
    slice = unwrapParens(slice);
  }
  if (slice.length !== 1) return null;
  const tok = slice[0];
  if (tok.type === "string") return tok.value;
  if (tok.type === "ident" && known.has(tok.value)) return known.get(tok.value);
  return null;
}

function skipTurbofish(tokens, idx) {
  if (tokens[idx]?.type !== "punct" || tokens[idx].value !== "::") return idx;
  if (tokens[idx + 1]?.type !== "punct" || tokens[idx + 1].value !== "<") return idx;
  let depth = 0;
  for (let k = idx + 1; k < tokens.length; k++) {
    if (tokens[k].type === "punct" && tokens[k].value === "<") depth++;
    else if (tokens[k].type === "punct" && tokens[k].value === ">") {
      depth--;
      if (depth === 0) return k + 1;
    }
  }
  return idx;
}

function storeAliasesFromUses(entries, rawStoreType) {
  const aliases = new Set();
  if (!rawStoreType) return aliases;
  aliases.add(rawStoreType);
  for (const entry of entries) {
    const last = entry.path[entry.path.length - 1];
    if (!entry.glob && last === rawStoreType && entry.alias && entry.alias !== "_") {
      aliases.add(entry.alias);
    }
  }
  return aliases;
}

function receiverEndsWithRawStore(tokens, dotIdx, storeAliases, storeCtors) {
  if (!storeAliases.size) return false;
  let k = dotIdx - 1;
  while (k >= 0 && tokens[k].type === "punct" && tokens[k].value === "?") k--;
  if (k < 0) return false;
  if (tokens[k].type === "punct" && tokens[k].value === ")") {
    let depth = 0;
    for (; k >= 0; k--) {
      if (tokens[k].type === "punct" && tokens[k].value === ")") depth++;
      else if (tokens[k].type === "punct" && tokens[k].value === "(") {
        depth--;
        if (depth === 0) { k--; break; }
      }
    }
  }
  const fnTok = tokens[k];
  const sepTok = tokens[k - 1];
  const typeTok = tokens[k - 2];
  return (
    fnTok?.type === "ident"
    && storeCtors.has(fnTok.value)
    && sepTok?.type === "punct" && sepTok.value === "::"
    && typeTok?.type === "ident" && storeAliases.has(typeTok.value)
  );
}

function isUfcsOnRawStore(tokens, identIdx, storeAliases) {
  if (!storeAliases.size) return false;
  return (
    tokens[identIdx - 1]?.type === "punct" && tokens[identIdx - 1].value === "::"
    && tokens[identIdx - 2]?.type === "ident" && storeAliases.has(tokens[identIdx - 2].value)
  );
}

function inSpans(spans, index) {
  return spans.some(([from, to]) => index >= from && index <= to);
}

export function sliceStoragePrefix(id) {
  const { common, directions } = sliceLayout();
  const parts = String(id).split("/");
  if (parts.length === 2 && parts[0] === common) return parts[1];
  if (parts.length === 3 && parts[0] === directions) return `${parts[1]}-${parts[2]}`;
  return String(id).replaceAll("/", "-");
}

function isJsonLeaf(name) {
  return name.endsWith(".json") && name.length > ".json".length && !name.startsWith(".");
}

function isCanonicalStateFile(name, prefix) {
  if (!name.startsWith(prefix)) return false;
  const rest = name.slice(prefix.length);
  if (rest === ".json") return true;
  if (!rest.startsWith(".") || !rest.endsWith(".json")) return false;
  const suffix = rest.slice(1, -".json".length);
  return (
    suffix.length > 0
    && !suffix.startsWith(".")
    && !suffix.endsWith(".")
    && !suffix.includes("..")
    && /^[A-Za-z0-9._-]+$/.test(suffix)
  );
}

function isValidSlicePath(rel, id, ownership, { allowPrivateLeaf = false } = {}) {
  if (!rel || rel.includes("\\") || rel.startsWith("/")) return false;
  const parts = rel.split("/");
  if (parts.some((seg) => !seg || seg === "." || seg === ".." || seg.startsWith("."))) return false;
  const first = parts[0];
  const stateDir = ownership.stateDir;
  if (first !== stateDir && ownership.reservedTopDirs.has(first)) return false;
  if (first === stateDir && parts.length >= 2) {
    const file = parts[1];
    for (const stem of ownership.platformStateStems) {
      if (file === `${stem}.json` || file.startsWith(`${stem}.`)) return false;
    }
  }
  if (allowPrivateLeaf && parts.length === 1 && isJsonLeaf(parts[0])) return true;
  const prefix = sliceStoragePrefix(id);
  if (parts.length === 2 && first === stateDir && isCanonicalStateFile(parts[1], prefix)) return true;
  if (parts.length >= 2 && first === prefix && !ownership.reservedTopDirs.has(first) && isJsonLeaf(parts[parts.length - 1])) {
    return true;
  }
  return false;
}

const emptyOwnershipMeta = () => ({
  dataBinders: new Set(),
  privateBinders: new Set(),
  ufcsOwnerArg: new Map(),
  rawStoreType: null,
  rawStoreConstructors: new Set(),
  rawStoreCustomConstructor: null,
  stateDir: "state",
  reservedTopDirs: new Set(),
  platformStateStems: new Set(),
});

function scanFile(file, known, writers, pathWriters = new Set(), meta = emptyOwnershipMeta()) {
  const text = readFileSync(file, "utf8");
  const tokens = tokenizeRust(text);
  const found = [];
  const allNames = new Set([...writers, ...pathWriters]);
  const { entries, ranges } = parseUses(tokens);
  const testSpans = rustTestSpans(tokens);
  const storeAliases = storeAliasesFromUses(entries, meta.rawStoreType);
  const inUse = new Uint8Array(tokens.length);
  for (const [from, to] of ranges) for (let k = from; k <= to && k < tokens.length; k++) inUse[k] = 1;
  let hasProdCustomStore = false;
  for (let i = 0; i < tokens.length; i++) {
    if (inUse[i] || inSpans(testSpans, i)) continue;
    if (meta.rawStoreCustomConstructor && tokens[i].type === "ident" && tokens[i].value === meta.rawStoreCustomConstructor && isUfcsOnRawStore(tokens, i, storeAliases)) {
      const openIdx = skipTurbofish(tokens, i + 1);
      if (tokens[openIdx]?.type === "punct" && tokens[openIdx].value === "(") hasProdCustomStore = true;
    }
  }
  for (const entry of entries) {
    const last = entry.path[entry.path.length - 1];
    if (!entry.glob && allNames.has(last) && entry.alias && entry.alias !== last) {
      found.push({
        kind: writers.has(last) ? "owner" : "path",
        key: null,
        call: last,
        index: entry.start,
        line: tokens[entry.start]?.line ?? 1,
        misuse: `${last} is renamed in use (as ${entry.alias})`,
      });
    }
  }
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (inUse[i] || tok.type !== "ident" || !allNames.has(tok.value)) continue;
    const prev = tokens[i - 1];
    if (prev?.value === "fn" && !prev.raw) continue;
    const isMethod = prev?.type === "punct" && prev.value === ".";
    const isOwner = writers.has(tok.value);
    const kind = isOwner ? "owner" : "path";
    const line = tok.line ?? 1;
    const openIdx = skipTurbofish(tokens, i + 1);
    if (!(tokens[openIdx]?.type === "punct" && tokens[openIdx].value === "(")) {
      found.push({ kind, key: null, call: tok.value, index: i, line, misuse: `${tok.value} is taken as a value, not called` });
      continue;
    }
    const args = callArgs(tokens, openIdx);
    const inTest = inSpans(testSpans, i);
    if (isOwner) {
      const argIdx = !isMethod && meta.ufcsOwnerArg.has(tok.value) ? meta.ufcsOwnerArg.get(tok.value) : 0;
      const key = literalOrConst(args[argIdx], known, false);
      found.push({ kind, key, call: tok.value, index: i, line, inTest });
      continue;
    }
    const unboundStore = isMethod
      ? receiverEndsWithRawStore(tokens, i - 1, storeAliases, meta.rawStoreConstructors)
      : isUfcsOnRawStore(tokens, i, storeAliases);
    const argIdx = isMethod ? 0 : 1;
    const key = literalOrConst(args[argIdx], known, true);
    found.push({ kind, key, call: tok.value, index: i, line, unboundStore, inTest });
  }
  return { writes: found, hasProdCustomStore };
}

/**
 * The ownership-sensitive calls of a file: `[{ kind, key, line, call, misuse, unboundStore, inTest }]`.
 * Rules (`writers`, `pathWriters`, binder roles, raw store type/constructors) come from `standard/canon/rules.json`.
 */
export function writesOf(file, known, writers, pathWriters = new Set(), meta = emptyOwnershipMeta()) {
  return scanFile(file, known, writers, pathWriters, meta).writes;
}

/** Errors for writes outside the owner, after the frozen list is applied. A frozen entry that matches nothing is an error. */
export function ownershipErrors({ root = ".", ids = null, rules: override } = {}) {
  const { ownership } = rulesFor(root, { rules: override });
  if (!ownership.writers.size) return [];
  const frozen = loadFrozen(root).filter((entry) => entry.kind === "foreign-write");
  const used = new Set();
  const errors = [];
  const allIds = discover(root, override);
  const byPrefix = new Map();
  for (const id of allIds) {
    const prefix = sliceStoragePrefix(id);
    const prev = byPrefix.get(prefix);
    if (prev && prev !== id) {
      errors.push(`${id}: storage prefix "${prefix}" clashes with ${prev}`);
    } else {
      byPrefix.set(prefix, id);
    }
  }
  const binderHint = [...ownership.dataBinders, ...ownership.privateBinders].join("/") || "owner";
  const rawTypeLabel = ownership.rawStoreType ?? "raw";
  const customCtorLabel = ownership.rawStoreCustomConstructor ? `${rawTypeLabel}::${ownership.rawStoreCustomConstructor}` : rawTypeLabel;
  for (const id of allIds) {
    if (ids && !ids.includes(id)) continue;
    const sliceRel = directory(id, root, override);
    const dir = join(root, sliceRel);
    if (!existsSync(dir)) continue;
    const files = rustFiles(dir);
    const { perFile: localConsts, shared: sharedConsts } = sliceConstants(files);
    const perFile = files.map((file) => {
      const known = mergedConstants(sharedConsts, localConsts.get(file));
      const rel = file.slice(dir.length + 1).replaceAll("\\", "/");
      const isProdLogic = rel.startsWith("logic/") && !/(?:^|\/)tests?\.rs$/.test(rel);
      const { writes, hasProdCustomStore } = scanFile(file, known, ownership.writers, ownership.pathWriters, ownership);
      return { rel, isProdLogic, writes, hasProdCustomStore };
    });
    let hasOwnDataBinding = false;
    let hasOwnPrivateBinding = false;
    let sliceHasProdCustomStore = false;
    for (const { isProdLogic, writes, hasProdCustomStore } of perFile) {
      if (isProdLogic && hasProdCustomStore) sliceHasProdCustomStore = true;
      for (const write of writes) {
        if (write.kind === "owner" && !write.misuse && write.key === id) {
          if (ownership.dataBinders.has(write.call)) hasOwnDataBinding = true;
          if (ownership.privateBinders.has(write.call)) hasOwnPrivateBinding = true;
        }
      }
    }
    const allowPrivateLeaf = hasOwnPrivateBinding;
    const hasSliceBinding = hasOwnDataBinding || hasOwnPrivateBinding;
    for (const { rel, isProdLogic, writes } of perFile) {
      for (const write of writes) {
        if (write.misuse) {
          errors.push(`${id}: ${rel}:${write.line}: ${write.misuse}: a document write must be visible as a direct call`);
          continue;
        }
        if (write.kind === "owner") {
          if (isProdLogic && !write.inTest && ownership.dataBinders.has(write.call) && sliceHasProdCustomStore) {
            errors.push(`${id}: ${rel}:${write.line}: binding ${write.call}(…) over an arbitrary ${customCtorLabel}(…) is forbidden in production code`);
            continue;
          }
          if (write.key === id) continue;
          const entry = frozen.find((item) => item.owner === id && item.key === write.key && rel.endsWith(item.file));
          if (entry) { used.add(entry); continue; }
          errors.push(write.key === null
            ? `${id}: ${rel}:${write.line}: the write key of ${write.call}(…) is not given as a literal or constant of the slice`
            : `${id}: ${rel}:${write.line}: write to another's key ${write.key} (the owner is only the slice with that id)`);
          continue;
        }
        if (write.unboundStore) {
          errors.push(`${id}: ${rel}:${write.line}: unbound call ${rawTypeLabel}::${write.call}(…) is forbidden: bind through ${binderHint}`);
          continue;
        }
        if (write.key === null) {
          if (!hasSliceBinding) {
            errors.push(`${id}: ${rel}:${write.line}: dynamic write ${write.call}(…) without binding to the slice owner (${binderHint})`);
          }
          continue;
        }
        if (isValidSlicePath(write.key, id, ownership, { allowPrivateLeaf })) continue;
        const entry = frozen.find((item) => item.owner === id && item.key === write.key && rel.endsWith(item.file));
        if (entry) { used.add(entry); continue; }
        errors.push(`${id}: ${rel}:${write.line}: write to another's or a service path ${write.key} (the owner is ${id})`);
      }
    }
  }
  if (!ids) {
    for (const entry of frozen) {
      if (!used.has(entry)) errors.push(`standard/frozen.json: entry ${entry.owner} → ${entry.key} no longer matches anything; remove it`);
    }
  }
  return errors;
}
