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
    return "прямой доступ к драйверу базы " + path[0];
  if (policy.rustFiles.some((prefix) => isPrefix(name, prefix))) return "файлы в обход хранилища платформы";
  if (policy.rustEnv.includes(name)) return "настройки в обход платформы";
  if (glob && [...policy.rustFiles, ...policy.rustEnv].some((prefix) => isPrefix(prefix, name)))
    return "непроверяемый импорт доступа к ресурсам платформы";
  if (path.some((p) => policy.testModules.includes(p)) && (path.length > 1 || imported))
    return "тестовая реализация в рабочем коде платформы";
  if (["env", "option_env"].includes(path.at(-1)) && tokens[last + 1]?.value === "!") {
    const arg = tokens[last + 3];
    if (arg?.type !== "string" || !policy.compileEnv.includes(arg.value))
      return "чтение настройки при компиляции в обход платформы";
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
      errors.push(file + ":" + token.line + ": модуль " + code[i + 1].value + " требует тестовой конфигурации");
  });
  return errors;
}

export function clientResourceErrors(file, text, policy, inner) {
  if (testPath(inner)) return [];
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  const errors = new Set();
  const at = (node, detail) => {
    const line = source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
    errors.add(file + ":" + line + ": " + detail + " в обход платформы");
  };
  const visit = (node) => {
    if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
      const key = ts.isPropertyAccessExpression(node) ? node.name.text : node.argumentExpression?.text;
      const base = node.expression.getText(source).replace(/\s+/g, "");
      if (key === "env" && /^(?:(?:globalThis\.)?(?:process|Deno|Bun)|import\.meta)$/.test(base))
        at(node, "чтение настройки");
    }
    if (ts.isStringLiteralLike(node) && (ts.isImportDeclaration(node.parent)
        || ts.isExportDeclaration(node.parent) || (ts.isCallExpression(node.parent)
          && ["require", "import"].includes(node.parent.expression.getText(source))))) {
      if (policy.jsDrivers.some((driver) => node.text === driver || node.text.startsWith(driver + "/")))
        at(node, "доступ к ресурсу " + node.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return [...errors];
}
