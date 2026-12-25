import ts from "typescript";
import { resourcePaths, rustTestSpans } from "../rust.mjs";

const isPrefix = (name, path) => name === path || name.startsWith(path + "::");
const testPath = (inner) => /^tests\/|\.(?:test|spec)\.[cm]?[jt]sx?$/.test(inner);

export function productionTokens(tokens, policy) {
  const tests = rustTestSpans(tokens, { testFeatures: new Set(policy.testFeatures) });
  return tests.length ? tokens.filter((_, i) => !tests.some(([a, b]) => i >= a && i <= b)) : tokens;
}

function rawReference(hit, tokens, policy) {
  const { path, glob, imported, last } = hit;
  const name = path.join("::");
  if (policy.rustDatabase.includes(path[0]) && (path.length > 1 || imported))
    return "direct access to database driver " + path[0];
  if (policy.rustFiles.some((prefix) => isPrefix(name, prefix))) return "files bypassing platform storage";
  if (policy.rustEnv.includes(name)) return "settings bypassing the platform";
  if (glob && [...policy.rustFiles, ...policy.rustEnv].some((prefix) => isPrefix(prefix, name)))
    return "unverifiable import of platform resource access";
  if (path.some((p) => policy.testModules.includes(p)) && (path.length > 1 || imported))
    return "test implementation in platform production code";
  if (["env", "option_env"].includes(path.at(-1)) && tokens[last + 1]?.value === "!") {
    const arg = tokens[last + 3];
    if (arg?.type !== "string" || !policy.compileEnv.includes(arg.value))
      return "reading a setting at compile time bypassing the platform";
  }
}

// Reject imports as well as invocations. A new method on a driver is still a database access.
export function rustResourceErrors(tokens, file, policy, inner) {
  if (testPath(inner)) return [];
  const code = productionTokens(tokens, policy);
  const errors = new Set();
  for (const hit of resourcePaths(code)) {
    const issue = rawReference(hit, code, policy);
    if (issue) errors.add(file + ":" + code[hit.at].line + ": " + issue);
  }
  return [...errors];
}

export function exportedTestErrors(tokens, file, policy) {
  const code = productionTokens(tokens, policy);
  const errors = [];
  code.forEach((token, i) => {
    if (token.value === "mod" && policy.testModules.includes(code[i + 1]?.value))
      errors.push(file + ":" + token.line + ": module " + code[i + 1].value + " requires a test configuration");
  });
  return errors;
}

export function clientResourceErrors(file, text, policy, inner) {
  if (testPath(inner)) return [];
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  const errors = new Set();
  const at = (node, detail) => {
    const line = source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
    errors.add(file + ":" + line + ": " + detail + " bypassing the platform");
  };
  const visit = (node) => {
    if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
      const key = ts.isPropertyAccessExpression(node) ? node.name.text : node.argumentExpression?.text;
      const base = node.expression.getText(source).replace(/\s+/g, "");
      if (key === "env" && /^(?:(?:globalThis\.)?(?:process|Deno|Bun)|import\.meta)$/.test(base))
        at(node, "reading a setting");
    }
    if (ts.isStringLiteralLike(node) && (ts.isImportDeclaration(node.parent)
        || ts.isExportDeclaration(node.parent) || (ts.isCallExpression(node.parent)
          && ["require", "import"].includes(node.parent.expression.getText(source))))) {
      if (policy.jsDrivers.some((driver) => node.text === driver || node.text.startsWith(driver + "/")))
        at(node, "access to resource " + node.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return [...errors];
}
