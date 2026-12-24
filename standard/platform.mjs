import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import ts from "typescript";
import { loadRules } from "./canon/rules.mjs";
import { exportedTestErrors } from "./canon/resources.mjs";
import { rustTestSpans, tokenizeRust } from "./rust.mjs";

// The platform serves every slice and names none of them: no public ID (`shared/crew`, `directions/ship/shipyard`) and no
// `/api/…` URL of a slice in the code of src/platform, apart from tests. What a platform needs to know about a slice it asks
// the catalog for, or the slice passes in. There are no exceptions.
const ID = /(?:\/api\/|(?<![A-Za-z0-9_./-]))(?:shared\/[a-z][a-z0-9-]*|directions\/[a-z][a-z0-9-]*\/[a-z][a-z0-9-]*)(?![A-Za-z0-9_.-])/;
// In a pattern (a regex literal, `new RegExp("…")`, String.raw) a slice is also named by a concrete direction alone (`directions\/ship\/…`);
// a generic pattern (`shared\/[\w-]+`, `directions\/[^/]+`) names none. `\/` is read as `/`.
const PATTERN_ID = /(?:\/api\/|(?<![A-Za-z0-9_./-]))(?:shared\/(?!features\b)[a-z][a-z0-9-]*|directions\/[a-z][a-z0-9-]*(?![A-Za-z0-9_-]|\[))/;
const PATTERN_ID_ALL = new RegExp(PATTERN_ID.source, "g");
const unescapeSlash = (text) => text.replaceAll("\\/", "/");
const TEST_FILE = /(?:\.test\.[cm]?[tj]sx?$|\.spec\.[cm]?[tj]sx?$|(?:^|\/)tests?\.rs$|(?:^|\/)tests?\/|(?:^|\/)__tests__\/)/;

function files(dir, out = [], skipDirs = new Set()) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    if (entry.name === "node_modules" || entry.name === "target" || entry.name.startsWith(".") || skipDirs.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) files(full, out, skipDirs);
    else if (/\.(?:rs|[cm]?[tj]sx?)$/.test(entry.name)) out.push(full);
  }
  return out;
}

function rustNames(text) {
  const tokens = tokenizeRust(text);
  const spans = rustTestSpans(tokens, { testFeatures: new Set(["test-support"]) });
  const found = [];
  tokens.forEach((token, index) => {
    if (token.type !== "string" || spans.some(([from, to]) => index >= from && index <= to)) return;
    const match = ID.exec(token.value);
    if (match) found.push({ name: match[0], line: token.line });
  });
  return found;
}

// A string that is the pattern of `RegExp(…)` / `new RegExp(…)`, or the text of String.raw`…`.
function isPatternText(node) {
  const parent = node.parent;
  if (!parent || typeof node.text !== "string") return false;
  if ((ts.isNewExpression(parent) || ts.isCallExpression(parent)) && parent.arguments?.[0] === node) return parent.expression.getText() === "RegExp";
  if (ts.isTaggedTemplateExpression(parent) && parent.template === node) return parent.tag.getText() === "String.raw";
  return ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node)
    ? ts.isTemplateExpression(parent) && ts.isTaggedTemplateExpression(parent.parent) && parent.parent.tag.getText() === "String.raw"
    : false;
}

function tsNames(text, name) {
  const source = ts.createSourceFile(name, text, ts.ScriptTarget.Latest, true);
  const found = [];
  const visit = (node) => {
    if (ts.isRegularExpressionLiteral(node) || isPatternText(node)) {
      for (const match of unescapeSlash(node.text).matchAll(PATTERN_ID_ALL)) found.push({ name: match[0], line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1 });
    } else if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node)) {
      const match = ID.exec(node.text);
      if (match) found.push({ name: match[0], line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1 });
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

/** Errors for the code of src/platform and standard/ that names a slice by public ID or `/api/…` URL; tests are outside. */
export function platformNameErrors({ root = ".", rules = loadRules() } = {}) {
  const errors = [];
  const scanArea = (relBase, label, skipDirs = new Set()) => {
    const base = join(root, relBase);
    for (const file of files(base, [], skipDirs)) {
      const rel = relative(root, file).replaceAll("\\", "/");
      if (TEST_FILE.test(rel)) continue;
      const text = readFileSync(file, "utf8");
      if (file.endsWith(".rs")) errors.push(...exportedTestErrors(tokenizeRust(text), rel, rules.resources));
      const names = file.endsWith(".rs") ? rustNames(text) : tsNames(text, file);
      // One error per file and name; it lists every line where the name stands.
      const lines = new Map();
      for (const { name, line } of names) lines.set(name, [...(lines.get(name) ?? []), line]);
      for (const [name, at] of lines) errors.push(`${rel}:${at.join(",")}: ${label} names slice ${name}; that knowledge belongs to the slice (folder, contract or parameter)`);
    }
  };
  scanArea("src/platform", "the platform");
  scanArea("standard", "the standard/ control tool", new Set(["template"]));
  return errors;
}
