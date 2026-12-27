import { isBuiltin } from "node:module";
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { directory, discover } from "./slices.mjs";

const JS_TS_EXT = /\.(?:[cm]?[tj]s|[tj]sx)$/i;
const CSS_EXT = /\.(?:css|pcss|postcss|scss|less)$/i;
const TEST_FILE = /\.(?:test|spec)\.(?:[cm]?[tj]s|[tj]sx)$/i;

const BIN_TO_PACKAGE = new Map([
  ["tsc", "typescript"],
  ["tsserver", "typescript"],
  ["vite", "vite"],
  ["vitest", "vitest"],
  ["oxlint", "oxlint"],
]);

function scriptKindFor(filePath) {
  switch (extname(filePath).toLowerCase()) {
    case ".tsx": return ts.ScriptKind.TSX;
    case ".jsx": return ts.ScriptKind.JSX;
    case ".js":
    case ".mjs":
    case ".cjs": return ts.ScriptKind.JS;
    default: return ts.ScriptKind.TS;
  }
}

function stripQueryHash(spec) {
  const q = spec.indexOf("?");
  const noQuery = q >= 0 ? spec.slice(0, q) : spec;
  const h = noQuery.indexOf("#", 1);
  return h >= 0 ? noQuery.slice(0, h) : noQuery;
}

function npmPackageName(spec) {
  const clean = stripQueryHash(spec.trim());
  if (!clean || clean.startsWith(".") || clean.startsWith("/") || clean.startsWith("#") ||
      clean.startsWith("~") || clean.includes("\\") || /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(clean)) {
    return null;
  }
  const parts = clean.split("/");
  if (parts.some((p) => p === "." || p === ".." || p === "")) return null;
  if (clean.startsWith("@")) {
    return parts.length >= 2 ? `${parts[0]}/${parts[1]}` : null;
  }
  return parts[0];
}

function walkFiles(dir, { skipDirs = new Set([".git", "node_modules", "target", "dist"]) } = {}) {
  const out = [];
  if (!existsSync(dir)) return out;
  const visit = (current) => {
    const entries = readdirSync(current, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
      if (skipDirs.has(entry.name)) continue;
      const full = join(current, entry.name);
      if (entry.isDirectory()) {
        visit(full);
      } else if (entry.isFile()) {
        out.push(full);
      }
    }
  };
  visit(dir);
  return out;
}

function collectJsTsSpecifiers(filePath, text) {
  const sf = ts.createSourceFile(filePath, text, ts.ScriptTarget.Latest, true, scriptKindFor(filePath));
  const specs = [];
  for (const ref of sf.typeReferenceDirectives) specs.push(ref.fileName);

  const visit = (node) => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteralLike(node.moduleSpecifier)) {
      specs.push(node.moduleSpecifier.text);
    } else if (ts.isExportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteralLike(node.moduleSpecifier)) {
      specs.push(node.moduleSpecifier.text);
    } else if (
      ts.isImportEqualsDeclaration(node) &&
      ts.isExternalModuleReference(node.moduleReference) &&
      ts.isStringLiteralLike(node.moduleReference.expression)
    ) {
      specs.push(node.moduleReference.expression.text);
    } else if (
      ts.isImportTypeNode(node) &&
      ts.isLiteralTypeNode(node.argument) &&
      ts.isStringLiteralLike(node.argument.literal)
    ) {
      specs.push(node.argument.literal.text);
    } else if (ts.isCallExpression(node) && node.arguments.length >= 1) {
      const arg = node.arguments[0];
      if (ts.isStringLiteralLike(arg)) {
        if (node.expression.kind === ts.SyntaxKind.ImportKeyword) {
          specs.push(arg.text);
        } else if (ts.isIdentifier(node.expression) && node.expression.text === "require") {
          specs.push(arg.text);
        } else if (
          ts.isPropertyAccessExpression(node.expression) &&
          node.expression.name.text === "resolve" &&
          ts.isMetaProperty(node.expression.expression) &&
          node.expression.expression.keywordToken === ts.SyntaxKind.ImportKeyword
        ) {
          specs.push(arg.text);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return specs;
}

function collectCssPackageSpecifiers(text) {
  const withoutComments = text.replace(/\/\*[\s\S]*?\*\//g, " ");
  const specs = [];
  for (const match of withoutComments.matchAll(/@import\s+(?:url\(\s*)?(?:"([^"]+)"|'([^']+)')/gi)) {
    specs.push(match[1] ?? match[2]);
  }
  return specs;
}

function typesTargetPackage(name) {
  if (!name.startsWith("@types/")) return null;
  const rest = name.slice("@types/".length);
  const scoped = rest.match(/^([^_]+)__(.+)$/);
  if (scoped) return `@${scoped[1]}/${scoped[2]}`;
  return rest;
}

function packagesUsedInScripts(scripts, declaredNames) {
  const used = new Set();
  if (!scripts || typeof scripts !== "object") return used;
  for (const command of Object.values(scripts)) {
    if (typeof command !== "string") continue;
    for (const token of command.split(/[\s;&|()]+/).filter(Boolean)) {
      const mapped = BIN_TO_PACKAGE.get(token);
      if (mapped && declaredNames.has(mapped)) used.add(mapped);
      if (declaredNames.has(token)) used.add(token);
    }
  }
  return used;
}

function auditNpmPackages(absRoot, errors) {
  const pkgPath = join(absRoot, "package.json");
  if (!existsSync(pkgPath)) {
    return { dependencies: [], devDependencies: [], runtimeUsed: [], devUsed: [] };
  }
  const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
  const deps = pkg.dependencies && typeof pkg.dependencies === "object" ? pkg.dependencies : {};
  const devDeps = pkg.devDependencies && typeof pkg.devDependencies === "object" ? pkg.devDependencies : {};
  const declaredRuntime = new Set(Object.keys(deps));
  const declaredDev = new Set(Object.keys(devDeps));
  const declaredAll = new Set([...declaredRuntime, ...declaredDev]);

  for (const [sectionName, section] of [["dependencies", deps], ["devDependencies", devDeps]]) {
    for (const [name, version] of Object.entries(section)) {
      if (typeof version === "string" && /^(?:file|link|workspace):/i.test(version)) {
        errors.push(`package.json (${sectionName}): a local package link is forbidden: ${name} (${version})`);
      }
    }
  }

  const tsAliases = new Set();
  const tsTypePackages = new Set();
  const tsconfigPath = join(absRoot, "tsconfig.json");
  if (existsSync(tsconfigPath)) {
    const parsed = ts.parseConfigFileTextToJson(tsconfigPath, readFileSync(tsconfigPath, "utf8"));
    const paths = parsed.config?.compilerOptions?.paths;
    if (paths && typeof paths === "object") {
      for (const key of Object.keys(paths)) tsAliases.add(key.replace(/\/\*$/, ""));
    }
    const types = parsed.config?.compilerOptions?.types;
    if (Array.isArray(types)) {
      for (const entry of types) {
        if (typeof entry !== "string") continue;
        const pkgName = npmPackageName(entry);
        if (pkgName) tsTypePackages.add(pkgName);
      }
    }
  }

  const runtimeUsed = new Set();
  const devUsed = new Set([...tsTypePackages, ...packagesUsedInScripts(pkg.scripts, declaredAll)]);

  const roots = [
    { dir: join(absRoot, "src"), kind: "code" },
    { dir: join(absRoot, "standard"), kind: "dev" },
    { dir: join(absRoot, "stack"), kind: "dev" },
  ];

  const files = [];
  for (const { dir, kind } of roots) {
    for (const full of walkFiles(dir)) {
      const rel = relative(absRoot, full).replace(/\\/g, "/");
      if (rel.startsWith("standard/template/")) continue;
      const isDev = kind === "dev" ||
        TEST_FILE.test(rel) ||
        rel.startsWith("stack/");
      files.push({ full, rel, isDev });
    }
  }
  for (const configName of ["vite.config.mjs", "vite.config.ts", "vite.config.js", "vite.config.mts"]) {
    const full = join(absRoot, configName);
    if (existsSync(full) && statSync(full).isFile()) {
      files.push({ full, rel: configName, isDev: true });
    }
  }

  const isIgnoredSpecifier = (raw) => {
    const clean = stripQueryHash(raw.trim());
    if (!clean) return true;
    if (clean.startsWith("node:") || isBuiltin(clean)) return true;
    if (tsAliases.has(clean)) return true;
    for (const alias of tsAliases) {
      if (clean.startsWith(alias + "/")) return true;
    }
    return false;
  };

  for (const { full, rel, isDev } of files) {
    let specs = [];
    if (JS_TS_EXT.test(rel)) {
      specs = collectJsTsSpecifiers(full, readFileSync(full, "utf8"));
    } else if (CSS_EXT.test(rel)) {
      specs = collectCssPackageSpecifiers(readFileSync(full, "utf8"));
    } else {
      continue;
    }

    for (const raw of specs) {
      if (isIgnoredSpecifier(raw)) continue;
      const pkgName = npmPackageName(raw);
      if (!pkgName) continue;
      if (isBuiltin(pkgName)) continue;

      if (isDev) {
        devUsed.add(pkgName);
        if (!declaredAll.has(pkgName)) {
          errors.push(`${rel}: undeclared npm package in a dev/test file: ${pkgName}`);
        }
      } else {
        runtimeUsed.add(pkgName);
        if (!declaredRuntime.has(pkgName)) {
          if (declaredDev.has(pkgName)) {
            errors.push(`${rel}: a devDependencies package is imported in production code: ${pkgName}`);
          } else {
            errors.push(`${rel}: undeclared npm package in production code: ${pkgName}`);
          }
        }
      }
    }
  }

  for (const name of [...declaredRuntime].sort()) {
    if (!runtimeUsed.has(name)) {
      errors.push(`package.json (dependencies): superfluous unused package: ${name}`);
    }
  }

  for (const name of [...declaredDev].sort()) {
    if (devUsed.has(name) || runtimeUsed.has(name)) continue;
    const typesOf = typesTargetPackage(name);
    if (typesOf && (declaredRuntime.has(typesOf) || declaredDev.has(typesOf))) continue;
    errors.push(`package.json (devDependencies): superfluous unused package: ${name}`);
  }

  return {
    dependencies: [...declaredRuntime].sort(),
    devDependencies: [...declaredDev].sort(),
    runtimeUsed: [...runtimeUsed].sort(),
    devUsed: [...devUsed].sort(),
  };
}

// --- Cargo workspace package audit ---

function parseWorkspaceMembers(cargoText) {
  const clean = cargoText.replace(/#[^\n]*/g, "");
  const wsSection = clean.match(/\[workspace\]([\s\S]*?)(?:\n\[|$)/);
  if (!wsSection) return [];
  const membersMatch = wsSection[1].match(/\bmembers\s*=\s*\[([\s\S]*?)\]/);
  if (!membersMatch) return [];
  const members = [];
  for (const m of membersMatch[1].matchAll(/"([^"]+)"|'([^']+)'/g)) {
    members.push(m[1] ?? m[2]);
  }
  return members;
}

function parseCargoDependencies(cargoText) {
  const deps = { dependencies: new Set(), devDependencies: new Set(), buildDependencies: new Set() };
  let section = "";
  for (const rawLine of cargoText.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const header = line.match(/^\[([^\]]+)\]$/);
    if (header) {
      section = header[1].trim();
      const dotted = section.match(/^(dependencies|dev-dependencies|build-dependencies)\.([A-Za-z0-9_-]+)$/);
      if (dotted) {
        const bucket = dotted[1] === "dependencies"
          ? deps.dependencies
          : dotted[1] === "dev-dependencies"
            ? deps.devDependencies
            : deps.buildDependencies;
        bucket.add(dotted[2]);
      }
      continue;
    }
    if (section === "dependencies" || section === "dev-dependencies" || section === "build-dependencies") {
      const m = line.match(/^([A-Za-z0-9_-]+)\s*=/);
      if (m) {
        const bucket = section === "dependencies"
          ? deps.dependencies
          : section === "dev-dependencies"
            ? deps.devDependencies
            : deps.buildDependencies;
        bucket.add(m[1]);
      }
    }
  }
  return deps;
}

function stripTomlComment(line) {
  let quote = null;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (quote) {
      if (quote === '"' && ch === "\\") { i++; continue; }
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") { quote = ch; continue; }
    if (ch === "#") return line.slice(0, i);
  }
  return line;
}

function tomlBracketDelta(text) {
  let delta = 0;
  let quote = null;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quote) {
      if (quote === '"' && ch === "\\") { i++; continue; }
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") { quote = ch; continue; }
    if (ch === "[" || ch === "{") delta++;
    else if (ch === "]" || ch === "}") delta--;
  }
  return delta;
}

function extractArrayStrings(arrayBody) {
  const out = [];
  for (const m of arrayBody.matchAll(/"([^"]*)"|'([^']*)'/g)) {
    out.push(m[1] ?? m[2]);
  }
  return out;
}

function findTestSupportLeaks(cargoText, member, errors) {
  const isTestSupport = (feat) => feat === "test-support" || feat.endsWith("/test-support");
  const report = (section, feat) => {
    errors.push(`${member}/Cargo.toml (${section}): enabling test feature "${feat}" is forbidden outside [dev-dependencies]`);
  };
  const inspectArray = (section, arrayBody) => {
    for (const feat of extractArrayStrings(arrayBody)) {
      if (isTestSupport(feat)) report(section, feat);
    }
  };
  const inspectEntry = (section, key, val) => {
    const isDepTable = /(?:^|\.)(?:dependencies|build-dependencies)$/.test(section);
    const isDottedDepTable = /(?:^|\.)(?:dependencies|build-dependencies)\.[A-Za-z0-9_-]+$/.test(section);
    if ((section === "features" && key === "default") || (isDottedDepTable && key === "features") || (isDepTable && key.endsWith(".features"))) {
      const m = val.match(/^\[([\s\S]*)\]$/);
      if (m) inspectArray(section, m[1]);
      return;
    }
    if (isDepTable && val.startsWith("{")) {
      const fm = val.match(/\bfeatures\s*=\s*\[([\s\S]*?)\]/);
      if (fm) inspectArray(section, fm[1]);
    }
  };

  let section = "";
  let pendingKey = null;
  let pendingVal = "";
  let depth = 0;
  const flush = () => {
    if (pendingKey !== null) {
      inspectEntry(section, pendingKey, pendingVal.trim());
      pendingKey = null;
      pendingVal = "";
      depth = 0;
    }
  };

  for (const rawLine of cargoText.split(/\r?\n/)) {
    const line = stripTomlComment(rawLine).trim();
    if (!line) continue;
    if (pendingKey !== null) {
      pendingVal += ` ${line}`;
      depth += tomlBracketDelta(line);
      if (depth <= 0) flush();
      continue;
    }
    const header = line.match(/^\[([^\]]+)\]$/);
    if (header) {
      section = header[1].trim();
      continue;
    }
    const eq = line.match(/^([A-Za-z0-9_.-]+)\s*=\s*([\s\S]*)$/);
    if (!eq) continue;
    const rhs = eq[2].trim();
    const d = tomlBracketDelta(rhs);
    if (d > 0) {
      pendingKey = eq[1];
      pendingVal = rhs;
      depth = d;
    } else {
      inspectEntry(section, eq[1], rhs);
    }
  }
  flush();
}

function collectRustIdentifiers(text) {
  const idents = new Set();
  let i = 0;
  const len = text.length;
  while (i < len) {
    const ch = text[i];
    if (ch === "/" && text[i + 1] === "/") {
      i += 2;
      while (i < len && text[i] !== "\n") i++;
      continue;
    }
    if (ch === "/" && text[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < len && depth > 0) {
        if (text[i] === "/" && text[i + 1] === "*") { depth++; i += 2; }
        else if (text[i] === "*" && text[i + 1] === "/") { depth--; i += 2; }
        else i++;
      }
      continue;
    }
    // Raw string literals r"..." / r#"..."# / br#"..."#
    if ((ch === "r" && (text[i + 1] === '"' || text[i + 1] === "#")) ||
        ((ch === "b" || ch === "c") && text[i + 1] === "r" && (text[i + 2] === '"' || text[i + 2] === "#"))) {
      let j = i + (ch === "r" ? 1 : 2);
      let hashes = 0;
      while (j < len && text[j] === "#") { hashes++; j++; }
      if (text[j] === '"') {
        const closing = '"' + "#".repeat(hashes);
        const end = text.indexOf(closing, j + 1);
        i = end < 0 ? len : end + closing.length;
        continue;
      }
    }
    if (ch === '"') {
      i++;
      while (i < len) {
        if (text[i] === "\\") { i += 2; continue; }
        if (text[i] === '"') { i++; break; }
        i++;
      }
      continue;
    }
    if (/[A-Za-z_]/.test(ch)) {
      const start = i;
      while (i < len && /[A-Za-z0-9_]/.test(text[i])) i++;
      idents.add(text.slice(start, i));
      continue;
    }
    i++;
  }
  return idents;
}

function auditCargoPackages(absRoot, errors) {
  const rootCargoPath = join(absRoot, "Cargo.toml");
  if (!existsSync(rootCargoPath)) return { members: [] };

  const members = parseWorkspaceMembers(readFileSync(rootCargoPath, "utf8"));
  const sliceRustFiles = discover(absRoot).flatMap((id) =>
    walkFiles(join(absRoot, directory(id, absRoot))).filter((f) => f.endsWith(".rs")),
  );

  const summary = [];
  for (const member of members) {
    const memberDir = join(absRoot, member);
    const cargoPath = join(memberDir, "Cargo.toml");
    if (!existsSync(cargoPath)) continue;
    const cargoText = readFileSync(cargoPath, "utf8");
    const deps = parseCargoDependencies(cargoText);
    findTestSupportLeaks(cargoText, member, errors);

    if (member === "src/platform/core") {
      for (const dep of [...deps.dependencies].sort()) {
        errors.push(`core/Cargo.toml: the core must depend only on the standard library (extra package ${dep})`);
      }
    }

    // Trees that share a cargo target directory can run another tree's build. Every crate's test binary carries
    // the anchor test that compares where it was compiled with the tree under check (app_core::tree).
    const crateRoot = ["src/lib.rs", "src/main.rs"].find((file) => existsSync(join(memberDir, file)));
    if (crateRoot) {
      const idents = collectRustIdentifiers(readFileSync(join(memberDir, crateRoot), "utf8"));
      if (!idents.has("built_from_the_tree_under_check") || !idents.has("assert_built_in_checked_tree")) {
        errors.push(`${member}: no tree anchor test (#[test] fn built_from_the_tree_under_check with app_core::tree::assert_built_in_checked_tree in ${crateRoot})`);
      }
    }

    const memberRustFiles = [
      ...walkFiles(join(memberDir, "src")).filter((f) => f.endsWith(".rs")),
      ...walkFiles(join(memberDir, "tests")).filter((f) => f.endsWith(".rs")),
      ...(member === "src/app/server" ? sliceRustFiles : []),
    ];
    const codeIdents = new Set();
    for (const file of memberRustFiles) {
      for (const id of collectRustIdentifiers(readFileSync(file, "utf8"))) codeIdents.add(id);
    }

    for (const [label, bucket] of [
      ["dependencies", deps.dependencies],
      ["dev-dependencies", deps.devDependencies],
    ]) {
      for (const dep of [...bucket].sort()) {
        const crateIdent = dep.replaceAll("-", "_");
        if (!codeIdents.has(crateIdent)) {
          errors.push(`${member}/Cargo.toml (${label}): superfluous unused Rust package: ${dep}`);
        }
      }
    }

    const buildRs = join(memberDir, "build.rs");
    const buildIdents = existsSync(buildRs)
      ? collectRustIdentifiers(readFileSync(buildRs, "utf8"))
      : new Set();
    for (const dep of [...deps.buildDependencies].sort()) {
      const crateIdent = dep.replaceAll("-", "_");
      if (!buildIdents.has(crateIdent)) {
        errors.push(`${member}/Cargo.toml (build-dependencies): superfluous unused Rust package: ${dep}`);
      }
    }

    summary.push({
      member,
      dependencies: [...deps.dependencies].sort(),
      devDependencies: [...deps.devDependencies].sort(),
      buildDependencies: [...deps.buildDependencies].sort(),
    });
  }

  return { members: summary };
}

export function auditPackages({ root = "." } = {}) {
  const absRoot = resolve(root);
  const errors = [];
  const npm = auditNpmPackages(absRoot, errors);
  const cargo = auditCargoPackages(absRoot, errors);
  return { ok: errors.length === 0, npm, cargo, errors };
}

export function assertPackagesClean(options = {}) {
  const result = auditPackages(options);
  if (!result.ok) {
    throw new Error(result.errors.join("\n"));
  }
  return result;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  const args = process.argv.slice(2);
  const json = args.includes("--json");
  try {
    const result = auditPackages();
    if (json) {
      console.log(JSON.stringify(result, null, 2));
    } else if (result.ok) {
      console.log(
        `Package audit: OK · npm (${result.npm.dependencies.length} runtime, ${result.npm.devDependencies.length} dev) · Cargo (${result.cargo.members.length} crates)`,
      );
    } else {
      console.error(result.errors.join("\n"));
    }
    if (!result.ok) process.exitCode = 1;
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
