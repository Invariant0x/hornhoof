import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { discover, directory, locate } from "./slices.mjs";

// The public contract of a slice lives in src/slices/<id>/contract/. Its shape is locked in
// decisions/contracts.lock.json: a field may be added, never removed, never changed between required and optional, never given another type
// without a human regenerating the lock (`node standard/contracts.mjs --update`).
const LOCK = "decisions/contracts.lock.json";

function files(dir) {
  const out = [];
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...files(full));
    else out.push(full);
  }
  return out;
}

function membersOf(node, out) {
  if (ts.isTypeLiteralNode(node) || ts.isInterfaceDeclaration(node)) {
    for (const member of node.members) {
      if (ts.isPropertySignature(member) && member.name) {
        const type = member.type ? member.type.getText().replace(/\s+/g, " ").trim() : "any";
        out[member.name.getText()] = `${member.questionToken ? "optional" : "required"} ${type}`;
      }
    }
  } else if (ts.isIntersectionTypeNode(node)) {
    for (const part of node.types) membersOf(part, out);
  } else if (ts.isParenthesizedTypeNode(node)) {
    membersOf(node.type, out);
  } else if (ts.isTypeReferenceNode(node) && node.typeName.getText() === "Readonly" && node.typeArguments?.length === 1) {
    // Readonly<{ … }> keeps the fields of what it wraps.
    membersOf(node.typeArguments[0], out);
  }
}

/** The exported declarations of a TypeScript contract file with their fields. */
export function typeShape(text, name = "contract.ts") {
  const source = ts.createSourceFile(name, text, ts.ScriptTarget.Latest, true);
  const shape = {};
  for (const statement of source.statements) {
    const exported = statement.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword);
    if (!exported) continue;
    if (ts.isInterfaceDeclaration(statement)) {
      const fields = {};
      membersOf(statement, fields);
      shape[statement.name.text] = fields;
    } else if (ts.isTypeAliasDeclaration(statement)) {
      const fields = {};
      membersOf(statement.type, fields);
      shape[statement.name.text] = fields;
    } else if (ts.isEnumDeclaration(statement) || ts.isClassDeclaration(statement) || ts.isFunctionDeclaration(statement)) {
      if (statement.name) shape[statement.name.text] = {};
    } else if (ts.isVariableStatement(statement)) {
      for (const declaration of statement.declarationList.declarations) shape[declaration.name.getText()] = {};
    }
  }
  return shape;
}

function kind(value) {
  return value === null ? "null" : Array.isArray(value) ? "array" : typeof value;
}

function jsonShape(text) {
  const value = JSON.parse(text);
  if (Array.isArray(value)) {
    const records = value.filter((item) => item && typeof item === "object" && !Array.isArray(item));
    if (!records.length) {
      // An array of plain values: lock what the elements are.
      return { "(item)": { "(element)": `required ${[...new Set(value.map(kind))].sort().join("|") || "any"}` } };
    }
    // An array of records: a key is required when every record has it, and keeps the kind of its values.
    const keys = [...new Set(records.flatMap((item) => Object.keys(item)))];
    return {
      "(item)": Object.fromEntries(
        keys.map((key) => [
          key,
          `${records.every((item) => key in item) ? "required" : "optional"} ${[...new Set(records.filter((item) => key in item).map((item) => kind(item[key])))].sort().join("|")}`,
        ]),
      ),
    };
  }
  // An object of data (a dictionary): only the keys are locked, not the values.
  return value && typeof value === "object"
    ? { "(json)": Object.fromEntries(Object.keys(value).map((key) => [key, "required"])) }
    : { "(json)": {} };
}

/** The current shape of every contract: `{ "<slice id>/<path inside contract/>": { Type: { field: "required"|"optional" } } }`. */
export function currentContracts(root = ".", ids = null) {
  const result = {};
  for (const id of discover(root)) {
    if (ids && !ids.includes(id)) continue;
    const base = join(root, directory(id, root), "contract");
    for (const file of files(base)) {
      const key = `${id}/${relative(base, file).replaceAll("\\", "/")}`;
      const text = readFileSync(file, "utf8");
      if (/\.tsx?$/.test(file)) result[key] = typeShape(text, file);
      else if (file.endsWith(".json")) result[key] = jsonShape(text);
      else result[key] = {};
    }
  }
  // The shared contract of the web host (`@contract`) belongs to no slice and is locked like the others.
  const shared = join(root, "src/platform/web/contract.ts");
  if (existsSync(shared)) result["platform/web/contract.ts"] = typeShape(readFileSync(shared, "utf8"), shared);
  return result;
}

export function readLock(root = ".") {
  const path = join(root, LOCK);
  return existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) : { version: 1, contracts: {} };
}

/** Errors for a contract that lost a file, a type or a field, or changed a field between required and optional. */
export function contractErrors({ root = ".", ids = null } = {}) {
  const lock = readLock(root).contracts ?? {};
  const now = currentContracts(root, null);
  const errors = [];
  for (const [file, types] of Object.entries(lock)) {
    const owner = locate("src/slices/" + file)?.name;
    if (ids && !ids.includes(owner) && !file.startsWith("platform/")) continue;
    if (!(file in now)) { errors.push(`${file}: файл контракта удалён`); continue; }
    for (const [type, fields] of Object.entries(types)) {
      if (!(type in now[file])) { errors.push(`${file}: тип ${type} удалён из контракта`); continue; }
      for (const [field, mode] of Object.entries(fields)) {
        const current = now[file][type][field];
        if (current === undefined) errors.push(`${file}: у ${type} удалено поле ${field}`);
        else if (current !== mode) {
          const [was, wasType = ""] = [mode.split(" ")[0], mode.slice(mode.indexOf(" ") + 1)];
          const [is, isType = ""] = [current.split(" ")[0], current.slice(current.indexOf(" ") + 1)];
          if (was !== is) errors.push(`${file}: у ${type} поле ${field} стало ${is === "optional" ? "необязательным" : "обязательным"}`);
          if (wasType !== isType) errors.push(`${file}: у ${type} поле ${field} сменило тип: было ${wasType}, стало ${isType}`);
        }
      }
    }
  }
  return errors;
}

export function updateLock(root = ".") {
  const lock = { version: readLock(root).version ?? 1, contracts: currentContracts(root) };
  mkdirSync(join(root, "decisions"), { recursive: true });
  writeFileSync(join(root, LOCK), JSON.stringify(lock, null, 2) + "\n");
  return lock;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  if (process.argv[2] === "--update") {
    const lock = updateLock();
    console.log(`Контракты зафиксированы: ${Object.keys(lock.contracts).length}`);
  } else {
    const errors = contractErrors();
    if (errors.length) { console.error(errors.join("\n")); process.exitCode = 1; }
    else console.log("Контракты: OK");
  }
}
