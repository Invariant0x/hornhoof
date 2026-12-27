// Rust source reading for the standard: one tokenizer and one reader of paths, shared by the boundary and the ownership checks.

export function tokenizeRust(text) {
  const tokens = [];
  let tokenAt = 0;
  const lineStarts = [0];
  for (let k = 0; k < text.length; k++) if (text[k] === "\n") lineStarts.push(k + 1);
  const lineAt = (pos) => {
    let lo = 0, hi = lineStarts.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (lineStarts[mid] <= pos) lo = mid; else hi = mid - 1; }
    return lo + 1;
  };
  // Every token knows the line it starts on.
  const push = (token) => { token.line = lineAt(tokenAt); tokens.push(token); };
  let i = 0;
  const len = text.length;

  const isIdentStart = (ch) => /[A-Za-z_]/.test(ch);
  const isIdentContinue = (ch) => /[A-Za-z0-9_]/.test(ch);

  const readRegularString = () => {
    let value = "";
    i++; // skip opening "
    while (i < len) {
      const ch = text[i];
      if (ch === "\\") {
        i++;
        if (i >= len) break;
        const esc = text[i];
        if (esc === "\n" || (esc === "\r" && text[i + 1] === "\n")) {
          if (esc === "\r") i++;
          i++;
          while (i < len && /[ \t\r\n]/.test(text[i])) i++;
          continue;
        }
        switch (esc) {
          case "n": value += "\n"; break;
          case "r": value += "\r"; break;
          case "t": value += "\t"; break;
          case "0": value += "\0"; break;
          case "\\": value += "\\"; break;
          case '"': value += '"'; break;
          case "'": value += "'"; break;
          case "x": {
            const hex = text.slice(i + 1, i + 3);
            if (/^[0-9a-fA-F]{2}$/.test(hex)) {
              value += String.fromCharCode(parseInt(hex, 16));
              i += 2;
            } else {
              value += esc;
            }
            break;
          }
          case "u": {
            const match = text.slice(i + 1).match(/^\{([0-9a-fA-F_]{1,8})\}/);
            if (match) {
              const cp = parseInt(match[1].replaceAll("_", ""), 16);
              if (Number.isFinite(cp) && cp <= 0x10ffff) value += String.fromCodePoint(cp);
              i += match[0].length;
            } else {
              value += esc;
            }
            break;
          }
          default: value += esc; break;
        }
        i++;
        continue;
      }
      if (ch === '"') {
        i++;
        break;
      }
      value += ch;
      i++;
    }
    return value;
  };

  const tryReadRawString = (prefixLen) => {
    let j = i + prefixLen;
    let hashes = 0;
    while (j < len && text[j] === "#") {
      hashes++;
      j++;
    }
    if (text[j] !== '"') return null;
    j++; // skip opening "
    const start = j;
    const closing = '"' + "#".repeat(hashes);
    const end = text.indexOf(closing, j);
    if (end < 0) {
      i = len;
      return text.slice(start);
    }
    i = end + closing.length;
    return text.slice(start, end);
  };

  while (i < len) {
    const ch = text[i];
    tokenAt = i;
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    // Line comment
    if (ch === "/" && text[i + 1] === "/") {
      i += 2;
      while (i < len && text[i] !== "\n") i++;
      continue;
    }
    // Nested block comment
    if (ch === "/" && text[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < len && depth > 0) {
        if (text[i] === "/" && text[i + 1] === "*") {
          depth++;
          i += 2;
        } else if (text[i] === "*" && text[i + 1] === "/") {
          depth--;
          i += 2;
        } else {
          i++;
        }
      }
      continue;
    }
    // Raw string: r"...", r#"..."#, br#"..."#, cr#"..."#
    if (ch === "r" && (text[i + 1] === '"' || text[i + 1] === "#")) {
      const raw = tryReadRawString(1);
      if (raw !== null) {
        push({ type: "string", value: raw });
        continue;
      }
    }
    if ((ch === "b" || ch === "c") && text[i + 1] === "r" && (text[i + 2] === '"' || text[i + 2] === "#")) {
      const raw = tryReadRawString(2);
      if (raw !== null) {
        push({ type: "string", value: raw });
        continue;
      }
    }
    // Byte/C string literal: b"...", c"..."
    if ((ch === "b" || ch === "c") && text[i + 1] === '"') {
      i++;
      push({ type: "string", value: readRegularString() });
      continue;
    }
    // Regular string literal
    if (ch === '"') {
      push({ type: "string", value: readRegularString() });
      continue;
    }
    // Byte char literal b'x'
    if (ch === "b" && text[i + 1] === "'") {
      i += 2;
      if (text[i] === "\\") i += 2;
      while (i < len && text[i] !== "'") i++;
      if (text[i] === "'") i++;
      push({ type: "char" });
      continue;
    }
    // Char literal vs lifetime
    if (ch === "'") {
      if (text[i + 1] === "\\") {
        i += 2;
        while (i < len && text[i] !== "'") i++;
        if (text[i] === "'") i++;
        push({ type: "char" });
        continue;
      }
      if (i + 2 < len && text[i + 1] !== "'" && text[i + 2] === "'") {
        i += 3;
        push({ type: "char" });
        continue;
      }
      push({ type: "punct", value: "'" });
      i++;
      continue;
    }
    // Raw identifier r#ident: the name without the prefix, marked `raw` (a keyword written raw is a plain name).
    if (ch === "r" && text[i + 1] === "#" && i + 2 < len && isIdentStart(text[i + 2])) {
      const start = i + 2;
      i += 2;
      while (i < len && isIdentContinue(text[i])) i++;
      push({ type: "ident", value: text.slice(start, i), raw: true });
      continue;
    }
    if (isIdentStart(ch)) {
      let start = i;
      while (i < len && isIdentContinue(text[i])) i++;
      push({ type: "ident", value: text.slice(start, i) });
      continue;
    }
    if (ch === ":" && text[i + 1] === ":") {
      push({ type: "punct", value: "::" });
      i += 2;
      continue;
    }
    push({ type: "punct", value: ch });
    i++;
  }
  return tokens;
}

// Inline-module depth of every token: `super::` inside `mod tests { }` first leaves that inline module.
export function inlineModuleDepths(tokens) {
  const moduleDepth = [];
  const stack = [];
  let depth = 0;
  for (let k = 0; k < tokens.length; k++) {
    const tk = tokens[k];
    if (tk.type === "punct" && tk.value === "{") {
      const isMod = tokens[k - 2]?.type === "ident" && tokens[k - 2].value === "mod" && tokens[k - 1]?.type === "ident";
      stack.push(isMod);
      if (isMod) depth++;
    } else if (tk.type === "punct" && tk.value === "}") {
      if (stack.pop()) depth--;
    }
    moduleDepth[k] = depth;
  }
  return moduleDepth;
}

function splitTopLevelArgs(tokens, start, end) {
  const args = [];
  let depth = 0;
  let current = [];
  for (let i = start; i < end; i++) {
    const tok = tokens[i];
    if (tok.type === "punct" && (tok.value === "(" || tok.value === "[" || tok.value === "{")) {
      depth++;
      current.push(tok);
    } else if (tok.type === "punct" && (tok.value === ")" || tok.value === "]" || tok.value === "}")) {
      if (depth > 0) depth--;
      current.push(tok);
    } else if (depth === 0 && tok.type === "punct" && tok.value === ",") {
      args.push(current);
      current = [];
    } else {
      current.push(tok);
    }
  }
  if (current.length) args.push(current);
  return args;
}

// Fail-closed: only `test`, an opted-in test feature, `all(..., <test-only>, ...)`, or
// `any(<test-only>, ...)` where EVERY branch is test-only counts as test-only.
// `not(...)`, mixed `any(test, unix)`, or malformed forms return false.
function isCfgTestOnly(argTokens, testFeatures) {
  if (!argTokens.length) return false;
  if (argTokens.length === 1) {
    return argTokens[0].type === "ident" && argTokens[0].value === "test" && !argTokens[0].raw;
  }
  if (
    argTokens.length === 3
    && testFeatures.size > 0
    && argTokens[0].type === "ident" && argTokens[0].value === "feature" && !argTokens[0].raw
    && argTokens[1].type === "punct" && argTokens[1].value === "="
    && argTokens[2].type === "string" && testFeatures.has(argTokens[2].value)
  ) {
    return true;
  }
  if (
    argTokens.length >= 3
    && argTokens[0].type === "ident" && !argTokens[0].raw
    && argTokens[1].type === "punct" && argTokens[1].value === "("
    && argTokens[argTokens.length - 1].type === "punct" && argTokens[argTokens.length - 1].value === ")"
  ) {
    const inner = splitTopLevelArgs(argTokens, 2, argTokens.length - 1);
    if (argTokens[0].value === "all") return inner.some((part) => isCfgTestOnly(part, testFeatures));
    if (argTokens[0].value === "any") return inner.length > 0 && inner.every((part) => isCfgTestOnly(part, testFeatures));
  }
  return false;
}

// Token spans guarded by test-only `#[cfg(...)]`, covering `mod`, `fn`, blocks, or `;`.
export function rustTestSpans(tokens, { testFeatures = new Set() } = {}) {
  const spans = [];
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i].value !== "#" || tokens[i + 1]?.value !== "[" || tokens[i + 2]?.value !== "cfg") continue;
    let depth = 0, k = i + 1;
    for (; k < tokens.length; k++) {
      if (tokens[k].value === "[") depth++;
      else if (tokens[k].value === "]" && --depth === 0) break;
    }
    if (tokens[i + 3]?.value !== "(" || tokens[k - 1]?.value !== ")") continue;
    const predArgs = splitTopLevelArgs(tokens, i + 4, k - 1);
    if (predArgs.length !== 1 || !isCfgTestOnly(predArgs[0], testFeatures)) continue;
    let j = k + 1;
    while (j < tokens.length && tokens[j].value !== "{" && tokens[j].value !== ";") j++;
    if (tokens[j]?.value === ";") {
      spans.push([i, j]);
      i = j;
      continue;
    }
    if (tokens[j]?.value !== "{") continue;
    let braces = 0, end = j;
    for (; end < tokens.length; end++) {
      if (tokens[end].value === "{") braces++;
      else if (tokens[end].value === "}" && --braces === 0) break;
    }
    spans.push([i, end]);
    i = end;
  }
  return spans;
}


const keyword = (token, name) => token?.type === "ident" && token.value === name && !token.raw;
const punct = (token, value) => token?.type === "punct" && token.value === value;

/**
 * Every `use` tree of the file as flat full paths, plus `extern crate`. `{ path, alias, glob, start, end }`:
 * `use a::{b, c::{self as d, e}, f::*}` gives a::b, a::c as d, a::c::e and a::f (glob). A leading `::` is dropped (the
 * first segment is then a crate); `self` as the last segment names its parent. `ranges` are the token spans of the
 * statements, which are not expressions.
 */
export function parseUses(tokens) {
  const entries = [];
  const ranges = [];
  const tree = (i, prefix, start) => {
    // One tree starting at token i; returns the index after it.
    if (punct(tokens[i], "::")) i++;
    const path = [...prefix];
    for (;;) {
      const tok = tokens[i];
      if (tok?.type === "ident" && !keyword(tok, "as")) {
        path.push(tok.value);
        i++;
        if (punct(tokens[i], "::")) { i++; continue; }
        break;
      }
      if (punct(tok, "{")) {
        i++;
        while (i < tokens.length && !punct(tokens[i], "}")) {
          i = tree(i, path, start);
          if (punct(tokens[i], ",")) i++;
        }
        return i + 1;
      }
      if (punct(tok, "*")) {
        entries.push({ path, alias: null, glob: true, start, end: i });
        return i + 1;
      }
      return i; // malformed: stop quietly
    }
    let alias = null;
    if (keyword(tokens[i], "as") && tokens[i + 1]?.type === "ident") { alias = tokens[i + 1].value; i += 2; }
    let flat = path;
    if (flat.length > prefix.length + 0 && flat[flat.length - 1] === "self" && flat.length > 1) flat = flat.slice(0, -1);
    entries.push({ path: flat, alias, glob: false, start, end: i });
    return i;
  };
  for (let i = 0; i < tokens.length; i++) {
    if (keyword(tokens[i], "use") && !(tokens[i - 1]?.type === "punct" && (tokens[i - 1].value === "." || tokens[i - 1].value === "::"))) {
      const end = tree(i + 1, [], i);
      ranges.push([i, end]);
      i = end;
    } else if (keyword(tokens[i], "extern") && keyword(tokens[i + 1], "crate") && tokens[i + 2]?.type === "ident") {
      const alias = keyword(tokens[i + 3], "as") ? tokens[i + 4]?.value ?? null : null;
      entries.push({ path: [tokens[i + 2].value], alias, glob: false, extern: true, start: i, end: i + 3 });
      ranges.push([i, i + (alias ? 5 : 3)]);
    }
  }
  return { entries, ranges };
}

/** The name a `use` entry brings into scope, or null (a glob, `as _`). */
const boundName = (entry) => (entry.glob ? null : entry.alias === "_" ? null : (entry.alias ?? entry.path[entry.path.length - 1]));

/** Resolves the first segment through the file's `use` names (repeatedly, a few steps); `crate`, `self`, `super` stay. */
function resolver(entries) {
  const table = new Map();
  for (const entry of entries) {
    const name = boundName(entry);
    if (name && !(entry.path.length === 1 && entry.path[0] === name && !entry.extern)) table.set(name, entry.path);
  }
  return (path) => {
    let out = path;
    const seen = new Set();
    while (!seen.has(out[0])) {
      seen.add(out[0]);
      const target = table.get(out[0]);
      if (!target || out[0] === "crate" || out[0] === "self" || out[0] === "super") break;
      const next = [...target, ...out.slice(1)];
      if (next.join("::") === out.join("::")) break;
      out = next;
    }
    return out;
  };
}

/** Maximal `a::b::c` paths of the code outside `use` statements: `{ path, at }` (at = token index of the first segment). */
function expressionPaths(tokens, ranges) {
  const inUse = new Uint8Array(tokens.length);
  for (const [from, to] of ranges) for (let k = from; k <= to && k < tokens.length; k++) inUse[k] = 1;
  const out = [];
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (inUse[i] || tok.type !== "ident" || keyword(tok, "as")) continue;
    if (punct(tokens[i - 1], "::") && tokens[i - 2]?.type === "ident") continue; // not the first segment
    if (punct(tokens[i - 1], ".")) continue; // a field or a method
    const path = [tok.value];
    let k = i + 1;
    while (punct(tokens[k], "::") && tokens[k + 1]?.type === "ident") { path.push(tokens[k + 1].value); k += 2; }
    out.push({ path, at: i });
    i = k - 1;
  }
  return out;
}

/**
 * The path rules of a slice's Rust file, applied to resolved full paths (aliases of `use` and `extern crate` followed,
 * a nested `super` counted):
 * - `super::` climbs at most `levels + inline depth` steps (`levels` = 0 switches the rule off);
 * - `crate::x` is the application: only the generated slice modules are named, and those are reported elsewhere;
 * - `app_server::` is the application;
 * - from `app_platform` the `closedModules` may not be taken; the crate root itself (a `use`, an alias, `{self as x}`,
 *   `extern crate … as`) and a glob over it cannot be checked and are errors.
 * `slice` switches the application and platform rules on (the same file kinds as the cross-slice module rule).
 */
export function rustPathErrors(tokens, { levels = 0, depths = [], slice = true, platformCore = false, closedModules = new Set() } = {}) {
  const errors = [];
  const { entries, ranges } = parseUses(tokens);
  const resolve = resolver(entries);
  const check = (raw, at, { glob = false, isUse = false } = {}) => {
    let path = raw.filter((seg, k) => !(seg === "self" && k === 0 && raw.length > 1));
    path = resolve(path);
    const depth = depths[at] ?? 0;
    let steps = 0;
    while (path[steps] === "super") steps++;
    if (levels && steps > levels + depth) {
      errors.push(`${"super::".repeat(steps)} leaves the slice module (at most ${levels + depth} steps are allowed)`);
    }
    if (!slice) return;
    const [head, second] = path;
    if (platformCore && (head === "app_platform" || /^(?:shared_in_|directions_in_)/.test(head))) {
      errors.push("the core cannot import a platform service or a slice");
    } else if (!platformCore && head === "crate" && second && !/^(?:shared_in_|directions_in_)/.test(second)) {
      errors.push(`the slice reaches into the application: crate::${second}; take the platform from app_platform::`);
    } else if (head === "app_server" && (path.length > 1 || isUse)) {
      errors.push("the slice reaches into the application: app_server::");
    } else if (head === "app_platform") {
      if (path.length === 1 && (isUse || glob)) errors.push("the app_platform root may not be imported whole or renamed (use … as, {self as …}, extern crate … as): nothing could be checked, take a module");
      else if (path.length > 1 && closedModules.has(second)) errors.push(`the slice takes something forbidden from the platform: app_platform::${second}`);
    }
  };
  for (const entry of entries) check(entry.path, entry.start, { glob: entry.glob, isUse: true });
  for (const { path, at } of expressionPaths(tokens, ranges)) check(path, at);
  return [...new Set(errors)];
}

/**
 * The places of the file where `target` (a full path such as `a::b::call`) is named, found through the resolved path of the
 * `use` trees: aliases, groups, `self as`, a glob over the parent, `extern crate`, the full path with a leading `::`.
 * `{ at, last, called }`: the first and last token of the path and whether `(` follows.
 */
export function resolvedUses(tokens, target) {
  const { entries, ranges } = parseUses(tokens);
  const resolve = resolver(entries);
  const wanted = target.join("::");
  const globbed = entries.some((entry) => entry.glob && entry.path.join("::") === target.slice(0, -1).join("::"));
  const hits = [];
  for (const { path, at } of expressionPaths(tokens, ranges)) {
    let resolved = resolve(path.filter((seg, k) => !(seg === "self" && k === 0 && path.length > 1)));
    if (globbed && resolved.length === 1 && resolved[0] === target.at(-1)) resolved = target;
    if (resolved.join("::") !== wanted) continue;
    const last = at + 2 * path.length - 2;
    hits.push({ at, last, called: punct(tokens[last + 1], "(") });
  }
  return hits;
}

/** Include imported names even if the use site occurs through an alias or a function value. */
export function* resourcePaths(tokens) {
  const { entries, ranges } = parseUses(tokens);
  const resolve = resolver(entries);
  for (const entry of entries) {
    yield { path: entry.path, at: entry.start, glob: entry.glob, imported: true };
    const path = resolve(entry.path);
    if (path !== entry.path) yield { path, at: entry.start, glob: entry.glob, imported: true };
  }
  for (const { path, at } of expressionPaths(tokens, ranges)) {
    const resolved = resolve(path);
    yield { path: resolved, at, last: at + 2 * path.length - 2 };
  }
}
