import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { select } from "./affected.mjs";
import { loadRules, rulesFor } from "./canon/rules.mjs";
import { productionTokens } from "./canon/resources.mjs";
import { loadFrozen } from "./frozen.mjs";
import { idOf, locate } from "./slices.mjs";
import { collectJsTsReferences, validateBoundaries, scriptKindFor } from "./boundaries.mjs";
import { assertPackagesClean } from "./packages.mjs";

const JS_TS_EXT = /\.(?:[cm]?[tj]s|[tj]sx)$/i;
const RUST_EXT = /\.rs$/i;
const TEST_FILE = /\.(?:test|spec)\.(?:[cm]?[tj]s|[tj]sx)$/i;

const GENERATED_PATH_RE = /(?:^|\/)(?:target|dist|node_modules|\.git|public|standard\/template)\/|\.(?:min\.(?:js|css)|d\.ts|lock)$|(?:^|\/)(?:package-lock\.json|Cargo\.lock)$/i;
const GENERATED_HEADER_RE = /@generated\b|DO NOT EDIT|AUTO-?GENERATED/;

const standard = loadRules();
export const DEFAULT_THRESHOLDS = Object.freeze({ ...standard.quality.thresholds });

export function isGeneratedSource(relPath, content = "") {
  const normalized = relPath.replace(/\\/g, "/");
  if (GENERATED_PATH_RE.test(normalized)) return true;
  if (content) {
    const head = content.split(/\r?\n/, 10).join("\n");
    if (GENERATED_HEADER_RE.test(head)) return true;
  }
  return false;
}

export function classifyArea(relPath) {
  const p = relPath.replace(/\\/g, "/");
  if (locate(p)?.inner) return "slice";
  if (p.startsWith("src/platform/core/")) return "core";
  if (p.startsWith("src/platform/web/")) return "integration:workspace";
  if (p.startsWith("src/platform/resources/")) return "integration:resources";
  if (p.startsWith("src/app/server/")) return "integration:server";
  if (p.startsWith("src/app/web/")) return "integration:preview";
  if (p.startsWith("src/app/launcher/")) return "integration:launcher";
  if (p.startsWith("standard/")) return "integration:tools";
  if (p.startsWith("stack/")) return "integration:stack";
  return "other";
}

function lineCount(text) {
  if (!text) return 0;
  const trimmed = text.endsWith("\n") ? text.slice(0, -1) : text;
  return trimmed ? trimmed.split(/\r?\n/).length : 0;
}

// --- TS / TSX / JS AST metrics & normalized tokens ---

function functionNameForTsNode(node, sf) {
  if (node.name && ts.isIdentifier(node.name)) return node.name.text;
  if (node.name && ts.isStringLiteralLike(node.name)) return node.name.text;
  const parent = node.parent;
  if (parent && ts.isVariableDeclaration(parent) && ts.isIdentifier(parent.name)) {
    return parent.name.text;
  }
  if (parent && ts.isPropertyAssignment(parent) && (ts.isIdentifier(parent.name) || ts.isStringLiteralLike(parent.name))) {
    return parent.name.text;
  }
  if (parent && ts.isBinaryExpression(parent) && parent.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
    return parent.left.getText(sf).slice(0, 48);
  }
  if (ts.isConstructorDeclaration(node)) return "constructor";
  const pos = sf.getLineAndCharacterOfPosition(node.getStart(sf));
  return `<anonymous@${pos.line + 1}>`;
}

function isTsFunctionLike(node) {
  return (
    ts.isFunctionDeclaration(node) ||
    ts.isMethodDeclaration(node) ||
    ts.isArrowFunction(node) ||
    ts.isFunctionExpression(node) ||
    ts.isGetAccessorDeclaration(node) ||
    ts.isSetAccessorDeclaration(node) ||
    ts.isConstructorDeclaration(node)
  );
}

function isTsControlFlow(node) {
  return (
    ts.isIfStatement(node) ||
    ts.isForStatement(node) ||
    ts.isForInStatement(node) ||
    ts.isForOfStatement(node) ||
    ts.isWhileStatement(node) ||
    ts.isDoStatement(node) ||
    ts.isSwitchStatement(node) ||
    ts.isCatchClause(node)
  );
}

export function analyzeTsFunctions(filePath, text) {
  const sf = ts.createSourceFile(filePath, text, ts.ScriptTarget.Latest, true, scriptKindFor(filePath));
  const functions = [];

  const measureBody = (body) => {
    let complexity = 1;
    let maxNesting = 0;

    const walk = (node, depth) => {
      if (node !== body && isTsFunctionLike(node)) return; // Nested function measured separately.
      let nextDepth = depth;
      const isElseIf = ts.isIfStatement(node) && node.parent && ts.isIfStatement(node.parent) && node.parent.elseStatement === node;
      if (isTsControlFlow(node) && !isElseIf) {
        nextDepth = depth + 1;
        if (nextDepth > maxNesting) maxNesting = nextDepth;
      }
      if (
        ts.isIfStatement(node) ||
        ts.isForStatement(node) ||
        ts.isForInStatement(node) ||
        ts.isForOfStatement(node) ||
        ts.isWhileStatement(node) ||
        ts.isDoStatement(node) ||
        ts.isCatchClause(node) ||
        ts.isConditionalExpression(node)
      ) {
        complexity++;
      } else if (ts.isCaseClause(node) && node.statements.length > 0) {
        complexity++;
      } else if (
        ts.isBinaryExpression(node) &&
        (node.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken ||
          node.operatorToken.kind === ts.SyntaxKind.BarBarToken ||
          node.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken)
      ) {
        complexity++;
      }
      ts.forEachChild(node, (child) => walk(child, nextDepth));
    };

    walk(body, 0);
    return { complexity, maxNesting };
  };

  const visit = (node) => {
    if (isTsFunctionLike(node) && node.body) {
      const startLine = sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1;
      const endLine = sf.getLineAndCharacterOfPosition(node.getEnd()).line + 1;
      const lines = endLine - startLine + 1;
      const { complexity, maxNesting } = measureBody(node.body);
      functions.push({
        name: functionNameForTsNode(node, sf),
        startLine,
        endLine,
        lines,
        complexity,
        maxNesting,
      });
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return functions;
}

function tokenizeTsForDuplicates(filePath, text) {
  const sf = ts.createSourceFile(filePath, text, ts.ScriptTarget.Latest, true, scriptKindFor(filePath));
  const tokens = [];

  const fields = new Set();
  const separate = new Set();
  const record = (node) => {
    // Preserve external member names. The interiors of neighbouring JSX props
    // are distinct expressions, not one algorithm spanning multiple handlers.
    if (ts.isPropertyAccessExpression(node) || ts.isJsxAttribute(node)) fields.add(node.name.getStart(sf));
    if (ts.isJsxExpression(node)) separate.add(node.getStart(sf));
    ts.forEachChild(node, record);
  };
  record(sf);

  const isTypeOnlyOrImportStatement = (stmt) =>
    ts.isImportDeclaration(stmt) ||
    ts.isExportDeclaration(stmt) ||
    ts.isInterfaceDeclaration(stmt) ||
    ts.isTypeAliasDeclaration(stmt);

  const emitNodeTokens = (node) => {
    const start = (ts.isFunctionDeclaration(node) && node.body ? node.body : node).getStart(sf);
    const end = node.getEnd();
    const scanner = ts.createScanner(ts.ScriptTarget.Latest, true, ts.LanguageVariant.Standard, text.slice(start, end));
    let kind = scanner.scan();
    while (kind !== ts.SyntaxKind.EndOfFileToken) {
      const absOffset = start + scanner.getTokenPos();
      const line = sf.getLineAndCharacterOfPosition(absOffset).line + 1;
      if (separate.has(absOffset)) tokens.push({ norm: "BOUNDARY", line });
      if (kind === ts.SyntaxKind.Identifier) {
        tokens.push({ norm: fields.has(absOffset) ? scanner.getTokenText() : "ID", line });
      } else if (
        kind === ts.SyntaxKind.StringLiteral ||
        kind === ts.SyntaxKind.NoSubstitutionTemplateLiteral ||
        kind === ts.SyntaxKind.TemplateHead ||
        kind === ts.SyntaxKind.TemplateMiddle ||
        kind === ts.SyntaxKind.TemplateTail
      ) {
        tokens.push({ norm: "STR", line });
      } else if (kind === ts.SyntaxKind.NumericLiteral || kind === ts.SyntaxKind.BigIntLiteral) {
        tokens.push({ norm: "NUM", line });
      } else if (kind !== ts.SyntaxKind.SemicolonToken && kind !== ts.SyntaxKind.CommaToken) {
        tokens.push({ norm: scanner.getTokenText(), line });
      }
      kind = scanner.scan();
    }
  };

  for (const stmt of sf.statements) {
    if (isTypeOnlyOrImportStatement(stmt)) continue;
    if (tokens.length && ts.isFunctionDeclaration(stmt)) {
      tokens.push({ norm: "BOUNDARY", line: sf.getLineAndCharacterOfPosition(stmt.getStart(sf)).line + 1 });
    }
    emitNodeTokens(stmt);
  }
  return tokens;
}

// --- Rust lexer, structural function metrics & normalized tokens ---

function lexRustWithLines(text) {
  const tokens = [];
  let i = 0;
  let line = 1;
  const len = text.length;

  const advance = (n = 1) => {
    for (let k = 0; k < n && i < len; k++) {
      if (text[i] === "\n") line++;
      i++;
    }
  };

  while (i < len) {
    const ch = text[i];
    if (/\s/.test(ch)) {
      advance(1);
      continue;
    }
    if (ch === "/" && text[i + 1] === "/") {
      advance(2);
      while (i < len && text[i] !== "\n") advance(1);
      continue;
    }
    if (ch === "/" && text[i + 1] === "*") {
      let depth = 1;
      advance(2);
      while (i < len && depth > 0) {
        if (text[i] === "/" && text[i + 1] === "*") { depth++; advance(2); }
        else if (text[i] === "*" && text[i + 1] === "/") { depth--; advance(2); }
        else advance(1);
      }
      continue;
    }
    const tokLine = line;
    // Raw string literals r"..." / r#"..."# / br#"..."# / cr#"..."#
    if ((ch === "r" && (text[i + 1] === '"' || text[i + 1] === "#")) ||
        ((ch === "b" || ch === "c") && text[i + 1] === "r" && (text[i + 2] === '"' || text[i + 2] === "#"))) {
      const prefix = ch === "r" ? 1 : 2;
      let j = i + prefix;
      let hashes = 0;
      while (j < len && text[j] === "#") { hashes++; j++; }
      if (text[j] === '"') {
        const closing = '"' + "#".repeat(hashes);
        const end = text.indexOf(closing, j + 1);
        const target = end < 0 ? len : end + closing.length;
        advance(target - i);
        tokens.push({ type: "string", value: "STR", line: tokLine });
        continue;
      }
    }
    if ((ch === "b" || ch === "c") && text[i + 1] === '"') {
      advance(2);
      while (i < len) {
        if (text[i] === "\\") { advance(2); continue; }
        if (text[i] === '"') { advance(1); break; }
        advance(1);
      }
      tokens.push({ type: "string", value: "STR", line: tokLine });
      continue;
    }
    if (ch === '"') {
      advance(1);
      while (i < len) {
        if (text[i] === "\\") { advance(2); continue; }
        if (text[i] === '"') { advance(1); break; }
        advance(1);
      }
      tokens.push({ type: "string", value: "STR", line: tokLine });
      continue;
    }
    if (ch === "b" && text[i + 1] === "'") {
      advance(2);
      if (text[i] === "\\") advance(2);
      while (i < len && text[i] !== "'") advance(1);
      if (text[i] === "'") advance(1);
      tokens.push({ type: "char", value: "CHAR", line: tokLine });
      continue;
    }
    if (ch === "'") {
      if (text[i + 1] === "\\") {
        advance(2);
        while (i < len && text[i] !== "'") advance(1);
        if (text[i] === "'") advance(1);
        tokens.push({ type: "char", value: "CHAR", line: tokLine });
        continue;
      }
      if (i + 2 < len && text[i + 1] !== "'" && text[i + 2] === "'") {
        advance(3);
        tokens.push({ type: "char", value: "CHAR", line: tokLine });
        continue;
      }
      advance(1);
      tokens.push({ type: "punct", value: "'", line: tokLine });
      continue;
    }
    if (/[A-Za-z_]/.test(ch)) {
      const start = i;
      while (i < len && /[A-Za-z0-9_]/.test(text[i])) advance(1);
      tokens.push({ type: "ident", value: text.slice(start, i), line: tokLine });
      continue;
    }
    if (/[0-9]/.test(ch)) {
      while (i < len && /[0-9a-zA-Z_.]/.test(text[i])) advance(1);
      tokens.push({ type: "number", value: "NUM", line: tokLine });
      continue;
    }
    const two = text.slice(i, i + 2);
    if (["&&", "||", "=>", "::", "->", "==", "!=", "<=", ">="].includes(two)) {
      advance(2);
      tokens.push({ type: "punct", value: two, line: tokLine });
      continue;
    }
    advance(1);
    tokens.push({ type: "punct", value: ch, line: tokLine });
  }
  return tokens;
}

const RUST_KEYWORDS = new Set([
  "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
  "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
  "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
  "trait", "true", "type", "unsafe", "use", "where", "while",
]);

function findMatchingBrace(tokens, openIdx) {
  let depth = 0;
  for (let i = openIdx; i < tokens.length; i++) {
    if (tokens[i].type === "punct") {
      if (tokens[i].value === "{") depth++;
      else if (tokens[i].value === "}") {
        depth--;
        if (depth === 0) return i;
      }
    }
  }
  return -1;
}

// The same function boundaries drive both the measurements and the copy check. Attributes,
// imports, struct fields and unrelated function signatures are not a single implementation.
function* rustFunctions(tokens) {
  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (tok.type !== "ident" || tok.value !== "fn") continue;
    const nameTok = tokens[i + 1];
    if (!nameTok || nameTok.type !== "ident") continue;

    // Walk forward past parameters/generics/return/where until `{` or `;`
    let j = i + 2;
    let parenDepth = 0;
    let angleDepth = 0;
    let braceIdx = -1;
    while (j < tokens.length) {
      const t = tokens[j];
      if (t.type === "punct") {
        if (t.value === "(" || t.value === "[") parenDepth++;
        else if (t.value === ")" || t.value === "]") parenDepth = Math.max(0, parenDepth - 1);
        else if (parenDepth === 0 && t.value === "<") angleDepth++;
        else if (parenDepth === 0 && t.value === ">") angleDepth = Math.max(0, angleDepth - 1);
        else if (parenDepth === 0 && angleDepth === 0 && t.value === ";") break;
        else if (parenDepth === 0 && angleDepth === 0 && t.value === "{") {
          braceIdx = j;
          break;
        }
      }
      j++;
    }
    if (braceIdx < 0) continue;
    const endIdx = findMatchingBrace(tokens, braceIdx);
    if (endIdx < 0) continue;

    yield { tok, nameTok, braceIdx, endIdx };
  }
}

export function analyzeRustFunctions(text) {
  const tokens = lexRustWithLines(text);
  const functions = [];
  for (const { tok, nameTok, braceIdx, endIdx } of rustFunctions(tokens)) {
    let complexity = 1;
    let maxNesting = 0;
    let controlDepth = 0;
    const controlBlockStack = [];
    let pendingControl = false;
    let inMatchArmCount = [];

    for (let k = braceIdx + 1; k < endIdx; k++) {
      const t = tokens[k];
      // Skip nested fn bodies when calculating outer function complexity
      if (t.type === "ident" && t.value === "fn" && tokens[k + 1]?.type === "ident") {
        let p = k + 2;
        let pd = 0;
        while (p < endIdx) {
          if (tokens[p].type === "punct" && (tokens[p].value === "(" || tokens[p].value === "[")) pd++;
          else if (tokens[p].type === "punct" && (tokens[p].value === ")" || tokens[p].value === "]")) pd = Math.max(0, pd - 1);
          else if (pd === 0 && tokens[p].type === "punct" && tokens[p].value === ";") { k = p; break; }
          else if (pd === 0 && tokens[p].type === "punct" && tokens[p].value === "{") {
            const nestedEnd = findMatchingBrace(tokens, p);
            if (nestedEnd > p) k = nestedEnd;
            break;
          }
          p++;
        }
        continue;
      }

      if (t.type === "ident" && (t.value === "if" || t.value === "while" || t.value === "for" || t.value === "loop")) {
        complexity++;
        pendingControl = true;
      } else if (t.type === "ident" && t.value === "match") {
        pendingControl = true;
        inMatchArmCount.push(0);
      } else if (t.type === "punct" && (t.value === "&&" || t.value === "||")) {
        complexity++;
      } else if (t.type === "punct" && t.value === "=>") {
        if (inMatchArmCount.length > 0) {
          inMatchArmCount[inMatchArmCount.length - 1]++;
          if (inMatchArmCount[inMatchArmCount.length - 1] > 1) complexity++;
        } else {
          complexity++;
        }
      } else if (t.type === "punct" && t.value === "{") {
        controlBlockStack.push(pendingControl);
        if (pendingControl) {
          controlDepth++;
          if (controlDepth > maxNesting) maxNesting = controlDepth;
          pendingControl = false;
        }
      } else if (t.type === "punct" && t.value === "}") {
        const wasControl = controlBlockStack.pop();
        if (wasControl) {
          controlDepth = Math.max(0, controlDepth - 1);
          if (inMatchArmCount.length > 0 && controlDepth < inMatchArmCount.length) {
            inMatchArmCount.pop();
          }
        }
      }
    }

    const startLine = tok.line;
    const endLine = tokens[endIdx].line;
    functions.push({
      name: nameTok.value,
      startLine,
      endLine,
      lines: endLine - startLine + 1,
      complexity,
      maxNesting,
    });
  }
  return functions;
}

function tokenizeRustForDuplicates(text) {
  const raw = productionTokens(lexRustWithLines(text), standard.resources);
  const tokens = [];
  let through = -1;
  for (const { braceIdx, endIdx } of rustFunctions(raw)) {
    if (braceIdx < through) continue; // nested functions are already in the outer body
    through = endIdx;
    if (tokens.length) tokens.push({ norm: "BOUNDARY", line: raw[braceIdx].line });
    let skipUse = false;
    for (let i = braceIdx; i <= endIdx; i++) {
      const t = raw[i];
      if (t.value === "use") skipUse = true;
      if (skipUse) {
        if (t.value === ";") skipUse = false;
        continue;
      }
      if (t.value === ";" || t.value === ",") continue;
      const field = raw[i - 1]?.value === "." || raw[i - 1]?.value === "::";
      const identifier = t.type === "ident" && !field && !RUST_KEYWORDS.has(t.value);
      tokens.push({ norm: identifier ? "ID" : t.value, line: t.line });
    }
  }
  return tokens;
}

// --- Substantial-block duplicate detection (local + cross-codebase) ---

function tokenizeForDuplicates(relPath, text) {
  if (JS_TS_EXT.test(relPath)) return tokenizeTsForDuplicates(relPath, text);
  if (RUST_EXT.test(relPath)) return tokenizeRustForDuplicates(text);
  return [];
}

function languageFamily(relPath) {
  if (JS_TS_EXT.test(relPath)) return "js";
  if (RUST_EXT.test(relPath)) return "rust";
  return null;
}

const EXEC_STRUCT_TOKENS = new Set([
  "if", "else", "for", "while", "do", "switch", "match", "loop", "return", "throw",
  "try", "catch", "await", "function", "fn", "let", "const", "var", "=>", "=", "+=", "-=",
  "==", "===", "!=", "!==", "&&", "||", "??",
]);
const RUNTIME_TOKENS = new Set([...EXEC_STRUCT_TOKENS].filter((token) =>
  !["const", "var", "=", "fn", "function"].includes(token)));
const DATA_LITERAL_TOKENS = new Set(["STR", "NUM", "CHAR", "[", "]", "{", "}", ":", "ID"]);

function isSubstantialExecutableWindow(tokens, start, len) {
  let execCount = 0, runtime = false;
  let dataOnlyCount = 0;
  for (let k = 0; k < len; k++) {
    const norm = tokens[start + k].norm;
    if (norm === "BOUNDARY") return false;
    if (EXEC_STRUCT_TOKENS.has(norm)) execCount++;
    // A table of data, field initializers and a list of JSX attributes do not run a procedure.
    if (RUNTIME_TOKENS.has(norm) || (norm === "(" && tokens[start + k - 1]?.norm === "ID")) runtime = true;
    if (DATA_LITERAL_TOKENS.has(norm)) dataOnlyCount++;
  }
  return runtime && execCount >= 4 && dataOnlyCount / len < 0.85;
}

function hashWindow(tokens, start, len) {
  let h = 2166136261;
  for (let k = 0; k < len; k++) {
    const s = tokens[start + k].norm;
    for (let c = 0; c < s.length; c++) {
      h ^= s.charCodeAt(c);
      h = Math.imul(h, 16777619);
    }
    h ^= 31;
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function windowsEqual(aTokens, aStart, bTokens, bStart, len) {
  for (let k = 0; k < len; k++) {
    if (aTokens[aStart + k].norm !== bTokens[bStart + k].norm) return false;
  }
  return true;
}

function collectCorpusFiles(absRoot) {
  const dirs = ["src", "standard", "stack"];
  const files = [];
  const skip = new Set([".git", "node_modules", "target", "dist"]);
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (skip.has(entry.name)) continue;
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.isFile()) {
        const rel = relative(absRoot, full).replace(/\\/g, "/");
        if (!languageFamily(rel)) continue;
        if (isGeneratedSource(rel)) continue;
        files.push(rel);
      }
    }
  };
  for (const d of dirs) walk(join(absRoot, d));
  return files;
}

// A boundary follows the owner, including when both files are part of the patch.
// Test fixtures and generated code do not count as competing implementations.
function implementationOwner(file) {
  const owner = locate(file);
  const inner = owner?.inner ?? file;
  if (TEST_FILE.test(inner) || /(?:^|\/)(?:tests?|__tests__|fixtures)(?:\/|\.rs$)/.test(inner)) return null;
  if (file.startsWith("src/platform/")) return "platform";
  return owner?.dir ?? null;
}

function crossesOwners(a, b) {
  const first = implementationOwner(a);
  const second = implementationOwner(b);
  return !!first && !!second && first !== second;
}

export function detectDuplicates(changedFiles, absRoot, thresholds = DEFAULT_THRESHOLDS, crossOnly = false) {
  if (!changedFiles.length) return [];
  const minTokens = thresholds.duplicateMinTokens;
  const minLines = thresholds.duplicateMinLines;
  const changedSet = new Set(changedFiles);

  const byLang = new Map([["js", []], ["rust", []]]);
  for (const rel of changedFiles) {
    const lang = languageFamily(rel);
    if (lang) byLang.get(lang).push(rel);
  }
  if (!byLang.get("js").length && !byLang.get("rust").length) return [];

  const corpusFiles = collectCorpusFiles(absRoot);
  const tokenCache = new Map();
  const getTokens = (rel) => {
    if (tokenCache.has(rel)) return tokenCache.get(rel);
    const full = join(absRoot, rel);
    if (!existsSync(full)) {
      tokenCache.set(rel, []);
      return [];
    }
    const content = readFileSync(full, "utf8");
    if (isGeneratedSource(rel, content)) {
      tokenCache.set(rel, []);
      return [];
    }
    const toks = tokenizeForDuplicates(rel, content);
    tokenCache.set(rel, toks);
    return toks;
  };

  const duplicates = [];

  for (const [lang, targetFiles] of byLang.entries()) {
    if (!targetFiles.length) continue;

    // Pre-collect only hashes present in targetFiles so the corpus index never allocates unused buckets.
    const targetHashes = new Set();
    for (const rel of targetFiles) {
      const toks = getTokens(rel);
      if (toks.length < minTokens) continue;
      for (let i = 0; i <= toks.length - minTokens; i++) {
        const spanLines = toks[i + minTokens - 1].line - toks[i].line + 1;
        if (spanLines < minLines || !isSubstantialExecutableWindow(toks, i, minTokens)) continue;
        targetHashes.add(hashWindow(toks, i, minTokens));
      }
    }
    if (!targetHashes.size) continue;

    // Build hash index over corpus files of the same language family, keeping only target-matching hashes.
    const index = new Map();
    const langCorpus = new Set([...corpusFiles.filter((f) => languageFamily(f) === lang), ...targetFiles]);
    for (const rel of langCorpus) {
      const toks = getTokens(rel);
      if (toks.length < minTokens) continue;
      for (let i = 0; i <= toks.length - minTokens; i++) {
        const spanLines = toks[i + minTokens - 1].line - toks[i].line + 1;
        if (spanLines < minLines || !isSubstantialExecutableWindow(toks, i, minTokens)) continue;
        const h = hashWindow(toks, i, minTokens);
        if (!targetHashes.has(h)) continue;
        let bucket = index.get(h);
        if (!bucket) {
          bucket = [];
          index.set(h, bucket);
        }
        bucket.push({ file: rel, pos: i });
      }
    }

    const seenPairs = new Set();
    for (const fileA of targetFiles) {
      const toksA = getTokens(fileA);
      if (toksA.length < minTokens) continue;

      let i = 0;
      while (i <= toksA.length - minTokens) {
        const spanLinesA = toksA[i + minTokens - 1].line - toksA[i].line + 1;
        if (spanLinesA < minLines || !isSubstantialExecutableWindow(toksA, i, minTokens)) {
          i++;
          continue;
        }
        const h = hashWindow(toksA, i, minTokens);
        const candidates = index.get(h);
        const matches = new Map();

        if (candidates && candidates.length > 1) {
          for (const cand of candidates) {
            const cross = crossesOwners(fileA, cand.file);
            if (crossOnly && !cross) continue;
            if (cand.file === fileA) {
              // Avoid self-overlap in same file
              if (cand.pos <= i + minTokens) continue;
            } else if (changedSet.has(cand.file) && cand.file < fileA) {
              // Already reported from the lexicographically earlier changed file
              continue;
            }
            const toksB = getTokens(cand.file);
            if (!windowsEqual(toksA, i, toksB, cand.pos, minTokens)) continue;

            // Extend match maximally
            let matchLen = minTokens;
            while (
              i + matchLen < toksA.length &&
              cand.pos + matchLen < toksB.length &&
              toksA[i + matchLen].norm !== "BOUNDARY" &&
              toksA[i + matchLen].norm === toksB[cand.pos + matchLen].norm &&
              (cand.file !== fileA || i + matchLen < cand.pos)
            ) {
              matchLen++;
            }
            const startLineA = toksA[i].line;
            const endLineA = toksA[i + matchLen - 1].line;
            const startLineB = toksB[cand.pos].line;
            const endLineB = toksB[cand.pos + matchLen - 1].line;
            if (endLineA - startLineA + 1 < minLines || endLineB - startLineB + 1 < minLines) continue;

            // A longer same-owner example or a fixture must never hide a competing runtime implementation.
            const kind = cross ? "duplicate-cross" : "duplicate-local";
            if (!matches.has(kind) || matchLen > matches.get(kind).tokens) {
              matches.set(kind, {
                kind,
                file: fileA,
                startLine: startLineA,
                endLine: endLineA,
                otherFile: cand.file,
                otherStartLine: startLineB,
                otherEndLine: endLineB,
                lines: endLineA - startLineA + 1,
                tokens: matchLen,
              });
            }
          }
        }

        for (const bestMatch of matches.values()) {
          const dedupKey = `${bestMatch.file}:${bestMatch.startLine}-${bestMatch.endLine}|${bestMatch.otherFile}:${bestMatch.otherStartLine}-${bestMatch.otherEndLine}`;
          if (!seenPairs.has(dedupKey)) {
            seenPairs.add(dedupKey);
            duplicates.push(bestMatch);
          }
        }
        i += matches.get("duplicate-cross")?.tokens ?? matches.get("duplicate-local")?.tokens ?? 1;
      }
    }
  }

  return duplicates;
}

// --- Git diff discovery & base file comparison ---

function copyFindings(files, root, config, cache, crossOnly = false) {
  function inBase(file, first, last) {
    const base = cache?.readBase(file);
    if (!base) return false;
    const part = cache.readCurrent(file).split(/\r?\n/).slice(first - 1, last).join("\n");
    return !!part && base.replaceAll("\r\n", "\n").includes(part);
  }
  return detectDuplicates(files, root, config, crossOnly).map((d) => {
    const alreadyThere = inBase(d.file, d.startLine, d.endLine)
      && inBase(d.otherFile, d.otherStartLine, d.otherEndLine);
    const from = d.file + ":" + d.startLine + "-" + d.endLine;
    const to = d.otherFile + ":" + d.otherStartLine + "-" + d.otherEndLine;
    return {
      kind: d.kind, status: alreadyThere ? "pre-existing" : "new",
      file: d.file, line: d.startLine, otherFile: d.otherFile, otherLine: d.otherStartLine,
      lines: d.lines, tokens: d.tokens,
      message: from + " duplicates " + to + " (" + d.lines + " lines, " + d.tokens + " tokens)",
    };
  });
}

/** A new project has no accepted code base. Check both sides of every cross-owner match. */
export function crossOwnerCopies(root, ids = null) {
  const files = collectCorpusFiles(root).filter(implementationOwner);
  if (new Set(files.map(implementationOwner)).size < 2) return [];
  const selected = ids && new Set(ids);
  const targets = selected ? files.filter((file) => selected.has(locate(file)?.name)) : files;
  return copyFindings(targets, root, DEFAULT_THRESHOLDS, null, true).map((d) => d.message);
}

function gitSync(args, cwd) {
  return execFileSync("git", args, { cwd, encoding: "utf8", timeout: 15_000, maxBuffer: 16 * 1024 * 1024 });
}

export function discoverChangedFiles({ root = ".", base = "HEAD" } = {}) {
  const absRoot = resolve(root);
  if (base?.startsWith("-")) throw new Error("Name a base branch or SHA");
  const head = gitSync(["rev-parse", "--revs-only", "HEAD"], absRoot).trim();
  if (!head) return { from: null, paths: [] };
  const from = base && base !== "HEAD" ? gitSync(["merge-base", base, "HEAD"], absRoot).trim() : "HEAD";
  const tracked = gitSync(["diff", "--name-only", "--no-renames", "-z", from, "--"], absRoot);
  const untracked = gitSync(["ls-files", "--others", "--exclude-standard", "-z"], absRoot);
  const paths = [...new Set((tracked + untracked).split("\0").filter(Boolean))].sort();
  return { from, paths };
}

// New path -> path in the base, for files that were moved (50% similarity), so a move does not make old code "new".
const renameMaps = new Map();
function renamesSince(absRoot, from) {
  const key = `${absRoot}\0${from}`;
  if (!renameMaps.has(key)) {
    const map = new Map();
    const res = spawnSync("git", ["diff", "-M50%", "--name-status", "-z", from, "--"], {
      cwd: absRoot, encoding: "utf8", timeout: 30_000, maxBuffer: 64 * 1024 * 1024,
    });
    if (res.status === 0) {
      const parts = res.stdout.split("\0");
      for (let i = 0; i < parts.length; i++) {
        if (/^R\d*$/.test(parts[i])) { map.set(parts[i + 2], parts[i + 1]); i += 2; }
        else if (/^[A-Z]\d*$/.test(parts[i])) i += 1;
      }
    }
    renameMaps.set(key, map);
  }
  return renameMaps.get(key);
}

function readBaseFile(absRoot, from, relPath) {
  if (!from) return null;
  const basePath = renamesSince(absRoot, from).get(relPath) ?? relPath;
  const res = spawnSync("git", ["show", `${from}:${basePath}`], {
    cwd: absRoot,
    encoding: "utf8",
    timeout: 10_000,
    maxBuffer: 16 * 1024 * 1024,
  });
  return res.status === 0 ? res.stdout : null;
}

// --- Existing external linter & formatter runners (no duplication!) ---

function runOxlint(absRoot, jsFiles) {
  if (!jsFiles.length) return { ran: false, ok: true, output: "" };
  const bin = join(absRoot, "node_modules", ".bin", "oxlint");
  if (!existsSync(bin)) {
    return { ran: false, ok: false, output: "oxlint unavailable: the mandatory lint check was not run (fail-closed)" };
  }
  let res = spawnSync(bin, ["--deny-warnings", ...jsFiles], {
    cwd: absRoot,
    encoding: "utf8",
    timeout: 60_000,
  });
  if (res.error && res.error.code === "EACCES") {
    res = spawnSync(process.execPath, [bin, "--deny-warnings", ...jsFiles], {
      cwd: absRoot,
      encoding: "utf8",
      timeout: 60_000,
    });
  }
  if (res.error) {
    return { ran: false, ok: false, output: `oxlint did not start: ${res.error.message}` };
  }
  return {
    ran: true,
    ok: res.status === 0,
    output: [res.stdout, res.stderr].filter(Boolean).join("\n").trim(),
  };
}

// Each file is checked on its own through stdin: rustfmt given a path also follows `#[path]` module declarations
// into other files, which would judge files that did not change.
function runRustfmt(absRoot, rsFiles) {
  if (!rsFiles.length) return { ran: false, ok: true, output: "" };
  const outputs = [];
  for (const rel of rsFiles) {
    const res = spawnSync("rustfmt", ["--check", "--edition", "2024"], {
      cwd: absRoot,
      input: readFileSync(join(absRoot, rel), "utf8"),
      encoding: "utf8",
      timeout: 60_000,
    });
    if (res.error) {
      return { ran: false, ok: false, output: `rustfmt unavailable (${res.error.code ?? res.error.message}): the formatting check was not run (fail-closed)` };
    }
    // Through stdin `rustfmt --check` exits 0 even when it prints a diff, so the printed diff decides.
    if (res.status !== 0 || res.stdout.trim()) outputs.push(`${rel}:\n${[res.stdout, res.stderr].filter(Boolean).join("\n").trim()}`);
  }
  return { ran: true, ok: outputs.length === 0, output: outputs.join("\n") };
}

function runGitDiffCheck(absRoot, from, paths) {
  if (!from || !paths.length) return { ran: false, ok: true, output: "" };
  const res = spawnSync("git", ["diff", "--check", from, "--", ...paths], {
    cwd: absRoot,
    encoding: "utf8",
    timeout: 15_000,
  });
  return {
    ran: true,
    ok: res.status === 0,
    output: [res.stdout, res.stderr].filter(Boolean).join("\n").trim(),
  };
}

function sliceIdFromPath(relPath, absRoot = ".") {
  const place = locate(relPath);
  return place?.inner ? idOf(place, absRoot) : null;
}

function checkDiffArchitecturalRules(absRoot, from, existingFiles, errors, diagnostics, cache) {
  const apiUrlRe = /["'`](\/api\/(?:shared|directions\/[a-z][a-z0-9-]*)?\/[a-z][a-z0-9-]*)(?:[/"'`?]|$)/g;
  const globalRootRe = /:global\(\s*(?:body|html|:root)\b/i;

  for (const rel of existingFiles) {
    const content = cache.readCurrent(rel);
    if (isGeneratedSource(rel, content)) continue;
    const baseContent = cache.readBase(rel);
    const sliceId = sliceIdFromPath(rel, absRoot);

    // C1: Global (non-module) CSS or :global(body|html|:root) introduced inside a slice
    if (sliceId && /\.css$/i.test(rel)) {
      if (!/\.module\.css$/i.test(rel) && baseContent === null) {
        errors.push({
          kind: "vsa-css-global",
          message: `${rel}: global CSS inside a slice is forbidden: use *.module.css`,
        });
      }
      if (globalRootRe.test(content) && (!baseContent || !globalRootRe.test(baseContent))) {
        errors.push({
          kind: "vsa-css-global",
          message: `${rel}: a new global selector :global(body|html|:root) inside a slice is forbidden`,
        });
      }
    }

    // F1: The kind controls whether a slice can declare an optional screen.
    if (sliceId && rel.endsWith("/feature.json")) {
      try {
        const meta = JSON.parse(content);
        const screen = rulesFor(absRoot).slice.screen;
        const allowed = new Set(["id", "title", "acceptance", ...(screen ? [screen.flag] : []),
          ...loadFrozen(absRoot).filter((e) => e.kind === "feature-schema" && e.owner === sliceId).map((e) => e.key)]);
        const extraKeys = Object.keys(meta).filter((k) => !allowed.has(k));
        if (extraKeys.length > 0) {
          errors.push({
            kind: "vsa-feature-schema",
            message: `${rel}: extra fields in feature.json (${extraKeys.join(", ")}); only ${[...allowed].join(", ")} are allowed`,
          });
        }
      } catch {
        // Invalid JSON is already reported by validateBoundaries.
      }
    }

    // A3: New hardcoded cross-slice /api/<other-slice> URL inside a slice (excluding tests)
    if (sliceId && languageFamily(rel) && !TEST_FILE.test(rel)) {
      const ownEndpoint = `/api/${sliceId}`;
      const baseUrls = new Set();
      if (baseContent) {
        for (const m of baseContent.matchAll(apiUrlRe)) baseUrls.add(m[1]);
      }
      for (const m of content.matchAll(apiUrlRe)) {
        const url = m[1];
        if (url === ownEndpoint || baseUrls.has(url)) continue;
        if (/^\/api\/(?:shared|directions\/[a-z][a-z0-9-]*)\/[a-z][a-z0-9-]*$/.test(url)) {
          errors.push({
            kind: "vsa-cross-slice-url",
            message: `${rel}: a hard-coded URL of another slice is forbidden: ${url}`,
          });
        }
      }
    }

    // B1: New runtime import of an internal slice module from the web host (src/app/*); slices reach each other through validateBoundaries:
    // only src/slices/<s>/ui/web/index.ts, the view and contract/ are public.
    if (rel.startsWith("src/app/") && JS_TS_EXT.test(rel) && !TEST_FILE.test(rel)) {
      const ownSlice = locate(rel)?.name ?? null;
      // Every runtime reference counts: import, export … from, import(), require, new URL, import.meta.glob
      // (Neon M01 BLOCKER-5: re-exports and dynamic imports used to pass). Type-only references are free.
      const collectHostSliceImports = (src) => {
        const found = new Set();
        for (const ref of collectJsTsReferences(rel, src)) {
          if (ref.isTypeOnly) continue;
          const spec = ref.spec;
          const path = spec.replace(/[?#].*$/, "").split(/(?:^|\/)slices\//).at(1);
          const canonical = path && locate("src/slices/" + path);
          if (canonical && canonical.name !== ownSlice) {
            const inner = canonical.inner.replace(/\.(?:tsx?|jsx?|mjs|cjs)$/, "");
            if (inner !== "ui/web" && inner !== "ui/web/index" && inner !== "ui/web/view" && !inner.startsWith("contract/") && inner !== "contract") found.add(spec);
          }
        }
        return found;
      };
      const baseImports = baseContent ? collectHostSliceImports(baseContent) : new Set();
      for (const spec of collectHostSliceImports(content)) {
        if (!baseImports.has(spec)) {
          errors.push({
            kind: "vsa-host-slice-internal",
            message: `${rel}: a new host import of an internal slice module is forbidden (allowed: ui/web/index, view, contract/ and type): ${spec}`,
          });
        }
      }
    }

    // D3 (advisory): New #[allow(dead_code)] outside #[cfg(test)] in changed Rust files
    if (RUST_EXT.test(rel)) {
      const countProdAllowDead = (src) => {
        const prodPart = src.split(/#\[cfg\(test\)\]/)[0] ?? "";
        return (prodPart.match(/#\[allow\([^)]*\bdead_code\b[^)]*\)\]/g) ?? []).length;
      };
      const curCount = countProdAllowDead(content);
      const prevCount = baseContent ? countProdAllowDead(baseContent) : 0;
      if (curCount > prevCount) {
        diagnostics.push({
          kind: "dead-code-allow",
          status: "new",
          file: rel,
          line: 1,
          value: curCount,
          baseValue: prevCount,
          message: `${rel}: #[allow(dead_code)] added outside tests (${prevCount}→${curCount})`,
        });
      }
    }
  }
}

// --- Main quality audit entry point ---

export function auditQuality({
  root = ".",
  base = "HEAD",
  runLint = true,
  runFmt = true,
  runBoundaries = true,
  runPackageAudit = true,
  thresholds = DEFAULT_THRESHOLDS,
} = {}) {
  const absRoot = resolve(root);
  const cfg = { ...DEFAULT_THRESHOLDS, ...thresholds };
  const { from, paths: allChanged } = discoverChangedFiles({ root: absRoot, base });

  const existingFiles = allChanged.filter((rel) => {
    const full = join(absRoot, rel);
    return existsSync(full) && statSync(full).isFile();
  });

  const currentCache = new Map();
  const baseCache = new Map();
  const cache = {
    readCurrent(rel) {
      if (!currentCache.has(rel)) currentCache.set(rel, readFileSync(join(absRoot, rel), "utf8"));
      return currentCache.get(rel);
    },
    readBase(rel) {
      if (!baseCache.has(rel)) baseCache.set(rel, readBaseFile(absRoot, from, rel));
      return baseCache.get(rel);
    },
  };

  const codeFiles = [];
  const skippedGenerated = [];
  for (const rel of existingFiles) {
    if (!languageFamily(rel)) continue;
    const content = cache.readCurrent(rel);
    if (isGeneratedSource(rel, content)) {
      skippedGenerated.push(rel);
      continue;
    }
    codeFiles.push(rel);
  }

  const errors = [];
  const diagnostics = [];
  const fileSummaries = [];

  // 1. Blocking VSA boundary check on affected targets
  if (runBoundaries && allChanged.length > 0) {
    const targets = select(allChanged, (p) => existsSync(join(absRoot, p)));
    if (targets.length > 0) {
      try {
        validateBoundaries(targets, { root: absRoot });
      } catch (err) {
        for (const line of String(err.message).split("\n").filter(Boolean)) {
          errors.push({ kind: "vsa-boundary", message: line });
        }
      }
    }
  }

  // 1b. Blocking diff-based VSA architectural checks (C1, A3, B1, F1) & advisory D3
  if (runBoundaries && existingFiles.length > 0) {
    checkDiffArchitecturalRules(absRoot, from, existingFiles, errors, diagnostics, cache);
  }

  // 2. Blocking package audit when manifests or code changed
  if (runPackageAudit && allChanged.length > 0 && existsSync(join(absRoot, "package.json"))) {
    try {
      assertPackagesClean({ root: absRoot });
    } catch (err) {
      for (const line of String(err.message).split("\n").filter(Boolean)) {
        errors.push({ kind: "package-audit", message: line });
      }
    }
  }

  // 3. Blocking existing linter (oxlint) & formatter (rustfmt) & git diff --check
  const jsFiles = codeFiles.filter((f) => JS_TS_EXT.test(f));
  // Every changed Rust file must be formatted. A file moved without a change of content (found through the rename
  // map) is not a change.
  const rsFiles = codeFiles.filter(
    (f) => RUST_EXT.test(f) && cache.readBase(f) !== cache.readCurrent(f),
  );

  const lintResult = runLint ? runOxlint(absRoot, jsFiles) : { ran: false, ok: true, output: "" };
  if (!lintResult.ok) {
    errors.push({ kind: "lint", message: lintResult.output || "oxlint failed" });
  }

  const fmtResult = runFmt ? runRustfmt(absRoot, rsFiles) : { ran: false, ok: true, output: "" };
  if (!fmtResult.ok) {
    errors.push({ kind: "format", message: fmtResult.output || "rustfmt --check failed" });
  }

  const diffCheckResult = runGitDiffCheck(absRoot, from, allChanged);
  if (diffCheckResult.ran && !diffCheckResult.ok) {
    errors.push({ kind: "whitespace", message: diffCheckResult.output });
  }

  // 4. Diagnostic (non-blocking) file size, function size & complexity with delta vs base
  for (const rel of codeFiles) {
    const content = cache.readCurrent(rel);
    const baseContent = cache.readBase(rel);
    const lines = lineCount(content);
    const baseLines = baseContent !== null ? lineCount(baseContent) : 0;
    const isTest = TEST_FILE.test(rel);
    const fileLimit = isTest ? cfg.testFileLines : cfg.fileLines;
    const fnLimit = isTest ? cfg.testFunctionLines : cfg.functionLines;

    const currentFns = JS_TS_EXT.test(rel) ? analyzeTsFunctions(rel, content) : analyzeRustFunctions(content);
    const baseFns = baseContent !== null
      ? (JS_TS_EXT.test(rel) ? analyzeTsFunctions(rel, baseContent) : analyzeRustFunctions(baseContent))
      : [];
    const keyFns = (fns) => {
      const counts = new Map();
      return fns.map((fn) => {
        const idx = counts.get(fn.name) ?? 0;
        counts.set(fn.name, idx + 1);
        return { fn, key: `${fn.name}#${idx}` };
      });
    };
    const baseFnMap = new Map(keyFns(baseFns).map(({ fn, key }) => [key, fn]));

    const fileDiags = [];
    if (lines > fileLimit) {
      const status = baseContent === null || baseLines <= fileLimit
        ? "new"
        : lines > baseLines
          ? "worsened"
          : "pre-existing";
      fileDiags.push({
        kind: "file-size",
        status,
        file: rel,
        line: 1,
        value: lines,
        limit: fileLimit,
        baseValue: baseContent !== null ? baseLines : null,
        message: `${rel}:1 file size ${lines} lines (limit ${fileLimit}, base ${baseContent !== null ? baseLines : "new"})`,
      });
    }

    const pushMetricDiag = (kind, fn, value, limit, prevValue, label) => {
      if (value <= limit) return;
      const status = prevValue == null || prevValue <= limit
        ? "new"
        : value > prevValue
          ? "worsened"
          : "pre-existing";
      fileDiags.push({
        kind,
        status,
        file: rel,
        line: fn.startLine,
        symbol: fn.name,
        value,
        limit,
        baseValue: prevValue ?? null,
        message: `${rel}:${fn.startLine} ${label} ${fn.name} = ${value} (limit ${limit}${prevValue != null ? `, base ${prevValue}` : ", new"})`,
      });
    };

    for (const { fn, key } of keyFns(currentFns)) {
      const prev = baseFnMap.get(key);
      pushMetricDiag("function-size", fn, fn.lines, fnLimit, prev?.lines, "lines in function");
      pushMetricDiag("function-complexity", fn, fn.complexity, cfg.functionComplexity, prev?.complexity, "complexity");
      pushMetricDiag("function-nesting", fn, fn.maxNesting, cfg.functionNesting, prev?.maxNesting, "nesting");
    }

    diagnostics.push(...fileDiags);
    fileSummaries.push({
      file: rel,
      area: classifyArea(rel),
      lines,
      baseLines: baseContent !== null ? baseLines : null,
      deltaLines: lines - baseLines,
      functions: currentFns.length,
      newDiagnostics: fileDiags.filter((d) => d.status === "new" || d.status === "worsened").length,
      preExistingDiagnostics: fileDiags.filter((d) => d.status === "pre-existing").length,
    });
  }

  // 5. Diagnostic (non-blocking) local & cross-file substantial-block duplication
  for (const copy of copyFindings(codeFiles, absRoot, cfg, cache)) {
    diagnostics.push(copy);
    if (copy.kind === "duplicate-cross" && copy.status !== "pre-existing") errors.push(copy);
  }

  return {
    ok: errors.length === 0,
    base: from ?? base,
    changedFiles: allChanged,
    codeFiles,
    skippedGenerated,
    integrationFiles: codeFiles.filter((f) => classifyArea(f).startsWith("integration:") || classifyArea(f) === "core"),
    checks: {
      lint: { ran: lintResult.ran, ok: lintResult.ok },
      format: { ran: fmtResult.ran, ok: fmtResult.ok },
      whitespace: { ran: diffCheckResult.ran, ok: diffCheckResult.ok },
    },
    thresholds: cfg,
    files: fileSummaries,
    errors,
    diagnostics,
  };
}

export function formatQualityReport(report) {
  const lines = [];
  const newDiags = report.diagnostics.filter((d) => d.status === "new" || d.status === "worsened");
  const preDiags = report.diagnostics.filter((d) => d.status === "pre-existing");

  lines.push(
    `Code quality (base: ${report.base ?? "explicit"}) · code files: ${report.codeFiles.length} (integration points: ${report.integrationFiles.length}) · errors (blocking): ${report.errors.length} · diagnostics: ${newDiags.length} new/worse, ${preDiags.length} previous`,
  );
  if (report.skippedGenerated.length) {
    lines.push(`Generated files skipped: ${report.skippedGenerated.length}`);
  }
  if (report.files.length) {
    lines.push("Files:");
    for (const f of report.files) {
      const basePart = f.baseLines === null ? `new (${f.lines})` : `${f.baseLines}→${f.lines} (${f.deltaLines >= 0 ? "+" : ""}${f.deltaLines})`;
      lines.push(`  - ${f.file} [${f.area}] · ${basePart} lines · functions: ${f.functions} · new diagnostics: ${f.newDiagnostics}`);
    }
  }
  if (report.errors.length) {
    lines.push("Blocking errors (ERROR):");
    for (const e of report.errors) lines.push(`  ✖ [${e.kind}] ${e.message}`);
  }
  if (newDiags.length) {
    lines.push("New and worsened diagnostics (ADVISORY, do not block the build):");
    for (const d of newDiags) lines.push(`  ⚠ [${d.kind}/${d.status}] ${d.message}`);
  }
  if (preDiags.length) {
    lines.push(`Previous diagnostics of the base (not worse): ${preDiags.length}`);
  }
  return lines.join("\n");
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  const args = process.argv.slice(2);
  let base = "HEAD";
  let json = false;

  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--json") json = true;
    else if (!args[i].startsWith("-")) base = args[i];
    else {
      console.error("Usage: node standard/quality.mjs [base] [--json]");
      process.exit(1);
    }
  }

  try {
    const report = auditQuality({ base });
    console.log(json ? JSON.stringify(report, null, 2) : formatQualityReport(report));
    if (!report.ok) process.exitCode = 1;
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
