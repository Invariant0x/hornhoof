import { isBuiltin } from "node:module";
import { existsSync, lstatSync, readFileSync, readdirSync, readlinkSync, realpathSync } from "node:fs";
import { basename, dirname, extname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { isFrozenRead, loadFrozen } from "./frozen.mjs";
import { inlineModuleDepths, resolvedUses, rustPathErrors, rustTestSpans, tokenizeRust } from "./rust.mjs";
import { clientResourceErrors, rustResourceErrors } from "./canon/resources.mjs";
import { rulesFor } from "./canon/rules.mjs";
import { directory, discover, locate, sliceFolders } from "./slices.mjs";
import { ignored, targetBranchErrors } from "./tree.mjs";

// The rules of the project being checked (standard/canon/rules.json for its kind), set by the entry points below.
let R = null;
let rulesOverride = null; // the raw rules a caller passed in, handed on to discover() and directory()
const rules = () => {
  if (!R) throw new Error("boundaries: project rules not loaded (call validateBoundaries)");
  return R;
};

const JS_TS_EXT = /\.(?:[cm]?[tj]s|[tj]sx)$/i;
const TS_EXT = /\.(?:[cm]?ts|tsx)$/i;
const CSS_EXT = /\.(?:css|pcss|postcss|scss|less)$/i;
const RUST_EXT = /\.rs$/i;
const CODE_EXT = /\.(?:[cm]?[tj]s|[tj]sx|css|pcss|postcss|scss|less|rs)$/i;
const REGISTRY_FILE = /^(?:index|registry)\.(?:[cm]?[tj]s|[tj]sx|rs)$|^mod\.rs$/i;

const TS_CANDIDATE_EXTS = [
  ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json", ".css", ".module.css",
];
const TS_INDEX_FILES = [
  "index.ts", "index.tsx", "index.mts", "index.cts", "index.js", "index.jsx", "index.mjs", "index.cjs",
];
const JS_TO_TS = new Map([
  [".js", [".ts", ".tsx"]],
  [".jsx", [".tsx", ".ts"]],
  [".mjs", [".mts"]],
  [".cjs", [".cts"]],
]);

function isWithin(child, parent) {
  const rel = relative(parent, child);
  return rel === "" || (!rel.startsWith("..") && !isAbsolute(rel));
}

function isAbsoluteSpec(spec) {
  return spec.startsWith("/") || spec.startsWith("\\") || /^[a-zA-Z]:[\\/]/.test(spec);
}

function hasUrlScheme(spec) {
  return /^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(spec);
}

function stripQueryHash(spec) {
  const q = spec.indexOf("?");
  const withoutQuery = q >= 0 ? spec.slice(0, q) : spec;
  const h = withoutQuery.indexOf("#", 1);
  return h >= 0 ? withoutQuery.slice(0, h) : withoutQuery;
}

function npmPackageName(spec) {
  if (!spec || spec.startsWith(".") || spec.startsWith("/") || spec.startsWith("#") || spec.includes("\\")) {
    return null;
  }
  const parts = spec.split("/");
  if (parts.some(p => p === "." || p === ".." || p === "")) return null;
  if (spec.startsWith("@")) {
    return parts.length >= 2 ? `${parts[0]}/${parts[1]}` : null;
  }
  return parts[0];
}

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

function extractAliasPatternsFromVite(root) {
  const aliases = [];
  const names = ["vite.config.mjs", "vite.config.ts", "vite.config.js", "vite.config.mts"];
  for (const file of ["", "stack"].flatMap((dir) => names.map((name) => join(root, dir, name)))) {
    if (!existsSync(file)) continue;
    const text = readFileSync(file, "utf8");
    const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, scriptKindFor(file));
    const addFind = (node) => {
      if (ts.isStringLiteralLike(node)) aliases.push({ type: "string", value: node.text });
      else if (ts.isRegularExpressionLiteral(node)) {
        const match = node.text.match(/^\/([\s\S]*)\/([a-z]*)$/);
        if (match) {
          try {
            aliases.push({ type: "regex", value: new RegExp(match[1], match[2]) });
          } catch {
            // Ignore unparseable regex literals.
          }
        }
      }
    };
    const visit = (node) => {
      if (ts.isPropertyAssignment(node)) {
        const propName = ts.isIdentifier(node.name) || ts.isStringLiteralLike(node.name) ? node.name.text : null;
        if (propName === "alias") {
          const init = node.initializer;
          if (ts.isObjectLiteralExpression(init)) {
            for (const prop of init.properties) {
              if (ts.isPropertyAssignment(prop) && (ts.isIdentifier(prop.name) || ts.isStringLiteralLike(prop.name))) {
                aliases.push({ type: "string", value: prop.name.text });
              }
            }
          } else if (ts.isArrayLiteralExpression(init)) {
            for (const el of init.elements) {
              if (!ts.isObjectLiteralExpression(el)) continue;
              for (const prop of el.properties) {
                if (ts.isPropertyAssignment(prop) &&
                    (ts.isIdentifier(prop.name) || ts.isStringLiteralLike(prop.name)) &&
                    prop.name.text === "find") {
                  addFind(prop.initializer);
                }
              }
            }
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sf);
  }
  return aliases.filter(a => a.type !== "string" || (!rules().deps.publicImports.has(a.value) && a.value !== rules().deps.contractAlias));
}

function loadPolicy(root) {
  const externalDeps = new Set();
  const pkgPath = join(root, "package.json");
  if (existsSync(pkgPath)) {
    const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
    for (const section of ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"]) {
      const deps = pkg[section];
      if (!deps || typeof deps !== "object") continue;
      for (const [name, version] of Object.entries(deps)) {
        if (typeof version === "string" && /^(?:file|link|workspace):/i.test(version)) continue;
        externalDeps.add(name);
      }
    }
  }

  const disallowedAliases = extractAliasPatternsFromVite(root);
  const tsconfigPath = join(root, "tsconfig.json");
  if (existsSync(tsconfigPath)) {
    const parsed = ts.parseConfigFileTextToJson(tsconfigPath, readFileSync(tsconfigPath, "utf8"));
    const paths = parsed.config?.compilerOptions?.paths;
    if (paths && typeof paths === "object") {
      for (const key of Object.keys(paths)) {
        if (key === rules().deps.contractAlias) continue;
        disallowedAliases.push({ type: "string", value: key });
      }
    }
  }
  const publicPaths = new Map();
  if (rules().open) {
    const web = join(root, "src/app/web");
    // An app can own its browser manifest below the repository root.
    for (const folder of [root, web]) {
      const manifest = join(folder, "package.json");
      const config = join(folder, "tsconfig.json");
      const pkg = existsSync(manifest) ? JSON.parse(readFileSync(manifest, "utf8")) : {};
      if (folder === web) {
        for (const section of ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"]) {
          for (const [name, spec] of Object.entries(pkg[section] ?? {})) {
            if (typeof spec === "string" && !/^(?:file|link|workspace):/i.test(spec)) externalDeps.add(name);
          }
        }
      }
      if (!existsSync(config)) continue;
      const opts = ts.parseConfigFileTextToJson(config, readFileSync(config, "utf8")).config?.compilerOptions ?? {};
      for (const [alias, paths] of Object.entries(opts.paths ?? {})) {
        if (!Array.isArray(paths) || paths.length !== 1 || typeof paths[0] !== "string") continue;
        const path = resolve(folder, opts.baseUrl ?? ".", paths[0]);
        if (alias.startsWith("#") && typeof pkg.imports?.[alias] === "string" && resolve(folder, pkg.imports[alias]) === path &&
            isWithin(path, join(root, "src/platform"))) publicPaths.set(alias, path);
        if (alias === "@slices/*" && path === join(root, rules().slice.root, "*")) publicPaths.set(alias, path);
        if (alias === "@platform/web" && path === join(root, "src/platform/web/index.ts")) publicPaths.set(alias, path);
        if (alias === "@platform/web/*" && path === join(root, "src/platform/web/*")) publicPaths.set(alias, path);
      }
    }
  }
  return { root, externalDeps, disallowedAliases, publicPaths };
}

function resolveWebAlias(spec, policy) {
  if (!policy.publicPaths || /[?\\]/.test(spec) || /(?:^|\/)\.{1,2}(?:\/|$)/.test(spec)) return null;
  if (policy.publicPaths.has(spec) && !spec.includes("*")) return policy.publicPaths.get(spec);
  for (const prefix of ["@platform/web/", "@slices/"]) {
    const target = policy.publicPaths.get(prefix + "*");
    if (!target || !spec.startsWith(prefix)) continue;
    const rest = spec.slice(prefix.length);
    if (/^[A-Za-z0-9_.-]+(?:\/[A-Za-z0-9_.-]+)*$/.test(rest)) return join(dirname(target), rest);
  }
  return null;
}

function matchesDisallowedAlias(spec, policy) {
  for (const alias of policy.disallowedAliases) {
    if (alias.type === "regex") {
      if (alias.value.test(spec)) return true;
      continue;
    }
    const pattern = alias.value;
    if (pattern.endsWith("/*")) {
      const prefix = pattern.slice(0, -1);
      if (spec.startsWith(prefix) || spec === pattern.slice(0, -2)) return true;
    } else if (pattern.endsWith("*")) {
      const prefix = pattern.slice(0, -1);
      if (spec.startsWith(prefix)) return true;
    } else if (pattern.endsWith("/")) {
      if (spec.startsWith(pattern)) return true;
    } else if (spec === pattern || spec.startsWith(pattern + "/")) {
      return true;
    }
  }
  return false;
}

function resolveCandidateFile(candidatePath, mode) {
  const candidates = [candidatePath];
  if (mode === "ts") {
    const ext = extname(candidatePath).toLowerCase();
    const mapped = JS_TO_TS.get(ext);
    if (mapped) {
      const stem = candidatePath.slice(0, -ext.length);
      for (const targetExt of mapped) candidates.push(stem + targetExt);
    }
    for (const extra of TS_CANDIDATE_EXTS) candidates.push(candidatePath + extra);
    for (const idx of TS_INDEX_FILES) candidates.push(join(candidatePath, idx));
  } else if (mode === "rust") {
    if (!candidatePath.endsWith(".rs")) {
      candidates.push(candidatePath + ".rs");
      candidates.push(join(candidatePath, "mod.rs"));
    }
  }

  for (const path of candidates) {
    try {
      const st = lstatSync(path);
      if (st.isFile() || st.isSymbolicLink()) return path;
    } catch {
      // Candidate does not exist.
    }
  }
  try {
    const st = lstatSync(candidatePath);
    if (st.isDirectory()) return candidatePath;
  } catch {
    // Path does not exist.
  }
  return null;
}

function checkPhysicalPath(candidatePath, boundaryDir, realBoundaryDir, mode, label, rawSpec, errors) {
  if (!isWithin(candidatePath, boundaryDir)) {
    errors.push(`${label}: path leaves the boundary: ${rawSpec}`);
    return;
  }
  const found = resolveCandidateFile(candidatePath, mode);
  if (found) {
    try {
      const realFound = realpathSync(found);
      if (!isWithin(realFound, realBoundaryDir)) {
        errors.push(`${label}: physical path leaves the boundary: ${rawSpec}`);
      }
    } catch {
      // Broken symlink: check link target lexically.
      try {
        const target = resolve(dirname(found), readlinkSync(found));
        if (!isWithin(target, boundaryDir)) {
          errors.push(`${label}: symlink points outside the boundary: ${rawSpec}`);
        }
      } catch {
        errors.push(`${label}: unreachable physical path: ${rawSpec}`);
      }
    }
    return;
  }

  // Target does not exist on disk yet: verify nearest existing ancestor is physically inside boundary.
  let cursor = dirname(candidatePath);
  while (true) {
    if (existsSync(cursor)) {
      try {
        const realAncestor = realpathSync(cursor);
        if (!isWithin(realAncestor, realBoundaryDir)) {
          errors.push(`${label}: physical path of an ancestor leaves the boundary: ${rawSpec}`);
        }
      } catch {
        errors.push(`${label}: unreachable ancestor path: ${rawSpec}`);
      }
      return;
    }
    const parent = dirname(cursor);
    if (parent === cursor) return;
    cursor = parent;
  }
}

function walkBoundary(boundaryDir, realBoundaryDir, labelPrefix, errors, { excludeDirs = new Set() } = {}) {
  const files = [];
  const visitedRealDirs = new Set([realBoundaryDir]);

  const walk = (dir) => {
    const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
      if (entry.name === ".git" || entry.name === "node_modules") continue;
      const fullPath = join(dir, entry.name);
      const relPath = relative(boundaryDir, fullPath);
      if (excludeDirs.has(relPath)) continue;
      const fileLabel = `${labelPrefix}/${relPath}`;
      const st = lstatSync(fullPath);

      if (st.isSymbolicLink()) {
        const linkRaw = readlinkSync(fullPath);
        const linkResolved = resolve(dirname(fullPath), linkRaw);
        let realTarget = null;
        try {
          realTarget = realpathSync(fullPath);
        } catch {
          // Broken symlink.
        }
        if (realTarget) {
          if (!isWithin(realTarget, realBoundaryDir)) {
            errors.push(`${fileLabel}: symlink leaves the boundary (${linkRaw})`);
            continue;
          }
          const targetStat = lstatSync(realTarget);
          if (targetStat.isDirectory()) {
            if (!visitedRealDirs.has(realTarget)) {
              visitedRealDirs.add(realTarget);
              walk(fullPath);
            }
          } else {
            files.push({ fullPath, relPath });
          }
        } else {
          if (!isWithin(linkResolved, boundaryDir)) {
            errors.push(`${fileLabel}: symlink points outside the boundary (${linkRaw})`);
          }
        }
        continue;
      }

      if (st.isDirectory()) {
        const realSub = realpathSync(fullPath);
        if (!isWithin(realSub, realBoundaryDir)) {
          errors.push(`${fileLabel}: physical folder leaves the boundary`);
          continue;
        }
        if (!visitedRealDirs.has(realSub)) {
          visitedRealDirs.add(realSub);
          walk(fullPath);
        }
      } else if (st.isFile()) {
        files.push({ fullPath, relPath });
      }
    }
  };

  walk(boundaryDir);
  return files;
}

// --- TypeScript / TSX / JavaScript analysis ---

function unwrapExpression(expr) {
  let current = expr;
  while (
    ts.isParenthesizedExpression(current) ||
    ts.isAsExpression(current) ||
    ts.isSatisfiesExpression(current) ||
    ts.isTypeAssertionExpression(current) ||
    ts.isNonNullExpression(current)
  ) {
    current = current.expression;
  }
  return current;
}

function extractStaticString(expr) {
  const node = unwrapExpression(expr);
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
    return { kind: "literal", value: node.text };
  }
  if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.PlusToken) {
    const left = extractStaticString(node.left);
    const right = extractStaticString(node.right);
    if (left.kind === "literal" && right.kind === "literal") {
      return { kind: "literal", value: left.value + right.value };
    }
  }
  if (ts.isTemplateExpression(node)) {
    return { kind: "template", head: node.head.text };
  }
  return { kind: "dynamic" };
}

function isImportMetaProperty(node, prop) {
  return (
    ts.isPropertyAccessExpression(node) &&
    node.name.text === prop &&
    ts.isMetaProperty(node.expression) &&
    node.expression.keywordToken === ts.SyntaxKind.ImportKeyword &&
    node.expression.name.text === "meta"
  );
}

function isTypeOnlyImportDeclaration(node) {
  const clause = node.importClause;
  if (!clause) return false;
  if (clause.isTypeOnly) return true;
  if (clause.name) return false;
  if (!clause.namedBindings) return false;
  if (ts.isNamespaceImport(clause.namedBindings)) return false;
  const elements = clause.namedBindings.elements;
  return elements.length > 0 && elements.every(el => el.isTypeOnly);
}

function isTypeOnlyExportDeclaration(node) {
  if (node.isTypeOnly) return true;
  if (node.exportClause && ts.isNamedExports(node.exportClause)) {
    const elements = node.exportClause.elements;
    return elements.length > 0 && elements.every(el => el.isTypeOnly);
  }
  return false;
}

export function collectJsTsReferences(filePath, text) {
  const sf = ts.createSourceFile(filePath, text, ts.ScriptTarget.Latest, true, scriptKindFor(filePath));
  const refs = [];
  const isTs = TS_EXT.test(filePath);

  for (const ref of sf.referencedFiles) {
    refs.push({ kind: "reference-path", spec: ref.fileName, isTypeOnly: true });
  }
  for (const ref of sf.typeReferenceDirectives) {
    refs.push({ kind: "reference-types", spec: ref.fileName, isTypeOnly: true });
  }

  const visit = (node) => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteralLike(node.moduleSpecifier)) {
      refs.push({
        kind: "import",
        spec: node.moduleSpecifier.text,
        isTypeOnly: isTs && isTypeOnlyImportDeclaration(node),
      });
    } else if (ts.isExportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteralLike(node.moduleSpecifier)) {
      refs.push({
        kind: "reexport",
        spec: node.moduleSpecifier.text,
        isTypeOnly: isTs && isTypeOnlyExportDeclaration(node),
      });
    } else if (
      ts.isImportEqualsDeclaration(node) &&
      ts.isExternalModuleReference(node.moduleReference) &&
      ts.isStringLiteralLike(node.moduleReference.expression)
    ) {
      refs.push({
        kind: "import-equals",
        spec: node.moduleReference.expression.text,
        isTypeOnly: isTs && Boolean(node.isTypeOnly),
      });
    } else if (
      ts.isImportTypeNode(node) &&
      ts.isLiteralTypeNode(node.argument) &&
      ts.isStringLiteralLike(node.argument.literal)
    ) {
      refs.push({
        kind: "import-type",
        spec: node.argument.literal.text,
        isTypeOnly: true,
      });
    } else if (ts.isCallExpression(node)) {
      if (node.expression.kind === ts.SyntaxKind.ImportKeyword && node.arguments.length >= 1) {
        const arg = extractStaticString(node.arguments[0]);
        if (arg.kind === "literal") {
          refs.push({ kind: "dynamic-import", spec: arg.value, isTypeOnly: false });
        } else if (arg.kind === "template") {
          refs.push({ kind: "dynamic-import-template", spec: arg.head, isTypeOnly: false });
        } else {
          refs.push({ kind: "dynamic-import-computed", spec: "<dynamic>", isTypeOnly: false });
        }
      } else if (ts.isIdentifier(node.expression) && node.expression.text === "require" && node.arguments.length >= 1) {
        const arg = extractStaticString(node.arguments[0]);
        if (arg.kind === "literal") {
          refs.push({ kind: "require", spec: arg.value, isTypeOnly: false });
        }
      } else if (isImportMetaProperty(node.expression, "glob") && node.arguments.length >= 1) {
        const arg = unwrapExpression(node.arguments[0]);
        const items = ts.isArrayLiteralExpression(arg) ? arg.elements : [arg];
        for (const item of items) {
          const str = extractStaticString(item);
          if (str.kind === "literal") {
            const pattern = str.value.startsWith("!") ? str.value.slice(1) : str.value;
            refs.push({ kind: "import-meta-glob", spec: pattern, isTypeOnly: false });
          }
        }
      } else if (isImportMetaProperty(node.expression, "resolve") && node.arguments.length >= 1) {
        const arg = extractStaticString(node.arguments[0]);
        if (arg.kind === "literal") {
          refs.push({ kind: "import-meta-resolve", spec: arg.value, isTypeOnly: false });
        }
      }
    } else if (
      ts.isNewExpression(node) &&
      ts.isIdentifier(node.expression) &&
      node.expression.text === "URL" &&
      node.arguments &&
      node.arguments.length >= 2 &&
      isImportMetaProperty(unwrapExpression(node.arguments[1]), "url")
    ) {
      const arg = extractStaticString(node.arguments[0]);
      if (arg.kind === "literal") {
        refs.push({ kind: "new-url", spec: arg.value, isTypeOnly: false });
      }
    }
    ts.forEachChild(node, visit);
  };

  visit(sf);
  return refs;
}

// Full IDs distinguish slices such as directions/one/door and directions/two/door.
// A directory outside the configured slice root (e.g. the platform) has no slice identity.
function addressOf(sliceDir) {
  const root = rules().slice.root;
  const path = resolve(sliceDir).replaceAll("\\", "/");
  const start = path.lastIndexOf(`/${root}/`);
  if (start < 0) return null;
  const id = path.slice(start + root.length + 2);
  return rules().slice.format.test(id) ? { base: path.slice(0, start + root.length + 1), id } : null;
}

export function foreignSlice(target, sliceDir) {
  const here = addressOf(sliceDir);
  if (!here || !isWithin(target, here.base) || isWithin(target, sliceDir)) return null;
  const inner = relative(here.base, target).replaceAll("\\", "/");
  const other = locate(`${rules().slice.root}/${inner}`, rules().raw);
  if (!other) return null;
  const { entryPattern, entryFolder, contractDir } = rules().deps;
  const entry = entryPattern.test(other.inner) || other.inner === entryFolder;
  const contract = other.inner === contractDir || other.inner.startsWith(`${contractDir}/`);
  return { from: here.id, name: other.name, dir: join(here.base, other.name), public: entry || contract, contract };
}

function checkScope(from, to, at, errors) {
  const scope = (id) => id.slice(0, id.lastIndexOf("/"));
  const dest = scope(to);
  if (dest === rules().slice.common || dest === scope(from)) return;
  errors.push(`${at}: forbidden dependency between scopes ${from} → ${to}`);
}

function validateSliceJsTsSpecifier(ref, filePath, sliceDir, realSliceDir, policy, label, errors) {
  const rawSpec = ref.spec;

  if (ref.kind === "new-url") {
    if (/^(?:https?:|data:|blob:)/i.test(rawSpec)) return;
    if (isAbsoluteSpec(rawSpec) || hasUrlScheme(rawSpec)) {
      errors.push(`${label}: absolute path is forbidden: ${rawSpec}`);
      return;
    }
    const clean = stripQueryHash(rawSpec);
    checkPhysicalPath(resolve(dirname(filePath), clean), sliceDir, realSliceDir, "ts", label, rawSpec, errors);
    return;
  }

  if (ref.kind === "reference-path") {
    if (isAbsoluteSpec(rawSpec) || hasUrlScheme(rawSpec)) {
      errors.push(`${label}: absolute path in reference is forbidden: ${rawSpec}`);
      return;
    }
    checkPhysicalPath(resolve(dirname(filePath), rawSpec), sliceDir, realSliceDir, "ts", label, rawSpec, errors);
    return;
  }

  if (ref.kind === "dynamic-import-computed") {
    errors.push(`${label}: non-static dynamic import inside a slice is forbidden`);
    return;
  }

  if (ref.kind === "dynamic-import-template") {
    const head = rawSpec;
    if (!head) {
      errors.push(`${label}: dynamic import without a static prefix inside a slice is forbidden`);
      return;
    }
    if (isAbsoluteSpec(head) || hasUrlScheme(head) || head.startsWith("#") ||
        head === rules().deps.contractAlias || head.startsWith(rules().deps.contractAlias + "/") ||
        head.startsWith("..") || head.split("/").includes("..")) {
      errors.push(`${label}: dynamic import leaves the slice: ${head}`);
      return;
    }
    if (head.startsWith("./")) {
      checkPhysicalPath(resolve(dirname(filePath), head), sliceDir, realSliceDir, "ts", label, head, errors);
      return;
    }
    const pkg = npmPackageName(head.replace(/\/$/, ""));
    if (!pkg || matchesDisallowedAlias(head, policy) || !policy.externalDeps.has(pkg)) {
      errors.push(`${label}: invalid dynamic import: ${head}`);
    }
    return;
  }

  if (ref.kind === "import-meta-glob") {
    if (isAbsoluteSpec(rawSpec) || hasUrlScheme(rawSpec) || !rawSpec.startsWith("./")) {
      errors.push(`${label}: import.meta.glob outside the slice: ${rawSpec}`);
      return;
    }
    if (rawSpec.split("/").includes("..")) {
      errors.push(`${label}: import.meta.glob outside the slice: ${rawSpec}`);
      return;
    }
    const staticPrefix = rawSpec.split(/[*?[{]/, 1)[0];
    if (staticPrefix) {
      checkPhysicalPath(resolve(dirname(filePath), staticPrefix), sliceDir, realSliceDir, "ts", label, rawSpec, errors);
    }
    return;
  }

  if (ref.kind === "reference-types") {
    const pkg = npmPackageName(rawSpec);
    if (!pkg || matchesDisallowedAlias(rawSpec, policy) || !policy.externalDeps.has(pkg)) {
      errors.push(`${label}: invalid reference types directive: ${rawSpec}`);
    }
    return;
  }

  // Offline asset builders run on Node. Built-ins never point to another slice.
  // In a project of any language a slice may run on Node; raw access to files and settings is refused by the resource check.
  if (isBuiltin(rawSpec) && (rules().open || (filePath.endsWith(".mjs") && rawSpec.startsWith("node:")))) return;

  // A declared alias never grants access to a private slice. Check its actual destination.
  const externalTarget = resolveWebAlias(rawSpec, policy);
  if (externalTarget) {
    if (isWithin(externalTarget, join(policy.root, rules().slice.root))) {
      const rel = relative(dirname(filePath), externalTarget).replaceAll("\\", "/");
      return validateSliceJsTsSpecifier({ ...ref, spec: rel.startsWith("../") ? rel : "./" + rel }, filePath, sliceDir, realSliceDir, policy, label, errors);
    }
    const found = resolveCandidateFile(externalTarget, "ts");
    if (!found || relative(realpathSync(policy.root), realpathSync(found)) !== relative(policy.root, resolve(found))) errors.push(`${label}: missing or redirected platform entry: ${rawSpec}`);
    return;
  }

  // Exact public imports
  if (rules().deps.publicImports.has(rawSpec)) return;

  // @contract is allowed ONLY for TypeScript type-only imports/re-exports
  if (rawSpec === rules().deps.contractAlias) {
    if (!ref.isTypeOnly) {
      errors.push(`${label}: @contract is allowed only for type imports (import type / export type)`);
    }
    return;
  }

  // Reject any other #... subpath or @contract/... / @contract?...
  if (rawSpec.startsWith("#") || rawSpec.startsWith(rules().deps.contractAlias + "/") || rawSpec.startsWith(rules().deps.contractAlias + "?")) {
    errors.push(`${label}: invalid import alias: ${rawSpec}`);
    return;
  }

  // Reject absolute paths, Vite /@fs /@id, Windows paths, URL schemes
  if (isAbsoluteSpec(rawSpec) || hasUrlScheme(rawSpec)) {
    errors.push(`${label}: direct absolute path or scheme is forbidden: ${rawSpec}`);
    return;
  }

  const cleanSpec = stripQueryHash(rawSpec);

  // Relative paths
  if (cleanSpec === "." || cleanSpec === ".." || cleanSpec.startsWith("./") || cleanSpec.startsWith("../")) {
    const target = resolve(dirname(filePath), cleanSpec);
    const foreign = foreignSlice(target, sliceDir);
    if (foreign) {
      checkScope(foreign.from, foreign.name, label, errors);
      if (foreign.public && !foreign.contract) sliceEdges.add(`${foreign.from}\0${foreign.name}`);
      // Another slice is reachable only through its public entry or its contract.
      if (!foreign.public) { errors.push(`${label}: import of another slice's internals ${foreign.name}: ${rawSpec}`); return; }
      const found = resolveCandidateFile(target, "ts");
      if (!found) { errors.push(`${label}: another slice ${foreign.name} has no such public entry: ${rawSpec}`); return; }
      // The public place must be public physically too: a symlink in contract/ must not lead inside (Neon M01 BLOCKER-2).
      let real = null;
      try { real = realpathSync(found); } catch { /* a broken link is not a public entry */ }
      const realForeign = real && foreignSlice(real, realSliceDir);
      if (!realForeign || realForeign.name !== foreign.name || !realForeign.public
        || relative(dirname(realSliceDir), real) !== relative(dirname(sliceDir), resolve(found))) {
        errors.push(`${label}: the public entry of another slice ${foreign.name} physically leads outside its public area: ${rawSpec}`);
      }
      return;
    }
    checkPhysicalPath(target, sliceDir, realSliceDir, "ts", label, rawSpec, errors);
    return;
  }

  // Reject configured Vite/tsconfig aliases
  if (matchesDisallowedAlias(cleanSpec, policy) || matchesDisallowedAlias(rawSpec, policy)) {
    errors.push(`${label}: import alias is forbidden: ${rawSpec}`);
    return;
  }

  // Bare specifier must be a declared npm external dependency without path traversal
  const pkg = npmPackageName(cleanSpec);
  if (!pkg || !policy.externalDeps.has(pkg)) {
    errors.push(`${label}: invalid external or root import: ${rawSpec}`);
  }
}

// --- CSS tokenization & analysis ---

function tokenizeCss(text) {
  const tokens = [];
  let i = 0;
  const len = text.length;

  const readString = (quote) => {
    let value = "";
    i++; // skip opening quote
    while (i < len) {
      const ch = text[i];
      if (ch === "\\") {
        i++;
        if (i < len) {
          if (text[i] === "\n") {
            i++;
          } else {
            value += text[i];
            i++;
          }
        }
        continue;
      }
      if (ch === quote) {
        i++;
        break;
      }
      value += ch;
      i++;
    }
    return value;
  };

  while (i < len) {
    const ch = text[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (ch === "/" && text[i + 1] === "*") {
      i += 2;
      while (i < len && !(text[i] === "*" && text[i + 1] === "/")) i++;
      i += 2;
      continue;
    }
    if (ch === '"' || ch === "'") {
      tokens.push({ type: "string", value: readString(ch) });
      continue;
    }
    if (";{}():,".includes(ch)) {
      tokens.push({ type: "punct", value: ch });
      i++;
      continue;
    }
    // Identifier or at-keyword
    let start = i;
    while (i < len && !/[\s;{}():,"']/.test(text[i]) && !(text[i] === "/" && text[i + 1] === "*")) {
      i++;
    }
    const word = text.slice(start, i);
    if (word.toLowerCase() === "url" && text[i] === "(") {
      i++; // skip '('
      while (i < len && /\s/.test(text[i])) i++;
      let urlVal = "";
      if (text[i] === '"' || text[i] === "'") {
        urlVal = readString(text[i]);
        while (i < len && /\s/.test(text[i])) i++;
        if (text[i] === ")") i++;
      } else {
        let raw = "";
        while (i < len && text[i] !== ")") {
          if (text[i] === "\\" && i + 1 < len) {
            raw += text[i + 1];
            i += 2;
            continue;
          }
          raw += text[i];
          i++;
        }
        if (text[i] === ")") i++;
        urlVal = raw.trim();
      }
      tokens.push({ type: "url", value: urlVal });
      continue;
    }
    tokens.push({ type: "ident", value: word });
  }
  return tokens;
}

function collectCssReferences(text) {
  const tokens = tokenizeCss(text);
  const refs = [];

  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (tok.type === "ident" && tok.value.toLowerCase() === "@import") {
      const next = tokens[i + 1];
      if (next && (next.type === "string" || next.type === "url")) {
        refs.push({ kind: "css-import", spec: next.value });
        i++; // consume target so it isn't re-checked as generic url
      }
      continue;
    }

    if (tok.type === "ident" && tok.value.toLowerCase() === "composes") {
      const prev = tokens[i - 1];
      const next = tokens[i + 1];
      const atDeclStart = !prev || (prev.type === "punct" && (prev.value === "{" || prev.value === ";" || prev.value === "}"));
      if (atDeclStart && next && next.type === "punct" && next.value === ":") {
        let j = i + 2;
        while (j < tokens.length && !(tokens[j].type === "punct" && (tokens[j].value === ";" || tokens[j].value === "}"))) {
          if (tokens[j].type === "ident" && tokens[j].value.toLowerCase() === "from") {
            const target = tokens[j + 1];
            if (target && target.type === "string") {
              refs.push({ kind: "css-composes", spec: target.value });
              j++;
            } else if (target && target.type === "ident" &&
                target.value.toLowerCase() !== "global" && target.value.toLowerCase() !== "local") {
              refs.push({ kind: "css-composes", spec: target.value });
              j++;
            }
          }
          j++;
        }
        i = j;
        continue;
      }
    }

    if (tok.type === "url") {
      refs.push({ kind: "css-url", spec: tok.value });
    }
  }
  return refs;
}

function validateSliceCssSpecifier(ref, filePath, sliceDir, realSliceDir, policy, label, errors) {
  const rawSpec = ref.spec.trim();
  if (!rawSpec) return;
  if (ref.kind === "css-import" && /^@platform\/web\/styles\/[a-zA-Z0-9_-]+\.css$/.test(rawSpec)) {
    const target = resolveWebAlias(rawSpec, policy);
    if (target && existsSync(target) && lstatSync(target).isFile() && relative(realpathSync(policy.root), realpathSync(target)) === relative(policy.root, target)) return;
  }

  if (ref.kind === "css-url") {
    if (rawSpec.startsWith("#") || /^(?:data:|https?:|blob:|about:)/i.test(rawSpec)) return;
  }

  if (rawSpec.startsWith("#") || rawSpec.startsWith("~")) {
    errors.push(`${label}: invalid CSS path (${ref.kind}): ${rawSpec}`);
    return;
  }

  if (isAbsoluteSpec(rawSpec) || hasUrlScheme(rawSpec)) {
    errors.push(`${label}: direct absolute path in CSS is forbidden (${ref.kind}): ${rawSpec}`);
    return;
  }

  const cleanSpec = stripQueryHash(rawSpec);
  if (cleanSpec === "." || cleanSpec === ".." || cleanSpec.startsWith("./") || cleanSpec.startsWith("../")) {
    checkPhysicalPath(resolve(dirname(filePath), cleanSpec), sliceDir, realSliceDir, "css", label, rawSpec, errors);
    return;
  }

  if (matchesDisallowedAlias(cleanSpec, policy) || matchesDisallowedAlias(rawSpec, policy)) {
    errors.push(`${label}: alias in CSS is forbidden (${ref.kind}): ${rawSpec}`);
    return;
  }

  // Declared npm external CSS dependency (e.g., @xterm/xterm/css/xterm.css)
  const pkg = npmPackageName(cleanSpec);
  if (pkg && policy.externalDeps.has(pkg)) return;

  // Bare local sibling path in CSS (e.g., @import "tokens.css") — allowed only if it resolves inside slice and exists physically inside slice
  if (!cleanSpec.startsWith("@") && !/^(?:shared|directions|core|infrastructure)\//.test(cleanSpec)) {
    const candidate = resolve(dirname(filePath), cleanSpec);
    if (isWithin(candidate, sliceDir)) {
      const found = resolveCandidateFile(candidate, "css");
      if (found) {
        checkPhysicalPath(candidate, sliceDir, realSliceDir, "css", label, rawSpec, errors);
        return;
      }
    }
  }

  errors.push(`${label}: invalid CSS path (${ref.kind}): ${rawSpec}`);
}

// --- Rust tokenization & analysis ---

export { tokenizeRust } from "./rust.mjs";

function extractBalanced(tokens, openIndex) {
  const open = tokens[openIndex]?.value;
  const close = open === "(" ? ")" : open === "[" ? "]" : open === "{" ? "}" : null;
  if (!close) return null;
  let depth = 0;
  for (let i = openIndex; i < tokens.length; i++) {
    if (tokens[i].type === "punct") {
      if (tokens[i].value === open) depth++;
      else if (tokens[i].value === close) {
        depth--;
        if (depth === 0) return { inner: tokens.slice(openIndex + 1, i), endIndex: i };
      }
    }
  }
  return null;
}

function splitTopLevelCommas(tokens) {
  const parts = [];
  let current = [];
  let depth = 0;
  for (const tok of tokens) {
    if (tok.type === "punct") {
      if ("([{".includes(tok.value)) depth++;
      else if (")]}".includes(tok.value)) depth--;
      else if (tok.value === "," && depth === 0) {
        parts.push(current);
        current = [];
        continue;
      }
    }
    current.push(tok);
  }
  if (current.length) parts.push(current);
  return parts;
}

function evalRustStringExpr(tokens) {
  if (tokens.length === 1 && tokens[0].type === "string") {
    return { ok: true, value: tokens[0].value };
  }
  // Support concat!("a", "b", ...) optionally prefixed by :: / std:: / core::
  let idx = 0;
  if (tokens[idx]?.type === "punct" && tokens[idx].value === "::") idx++;
  if (tokens[idx]?.type === "ident" && (tokens[idx].value === "std" || tokens[idx].value === "core") &&
      tokens[idx + 1]?.type === "punct" && tokens[idx + 1].value === "::") {
    idx += 2;
  }
  if (tokens[idx]?.type === "ident" && tokens[idx].value === "concat" &&
      tokens[idx + 1]?.type === "punct" && tokens[idx + 1].value === "!" &&
      tokens[idx + 2]?.type === "punct" && "([{".includes(tokens[idx + 2].value)) {
    const balanced = extractBalanced(tokens, idx + 2);
    if (balanced && balanced.endIndex === tokens.length - 1) {
      let combined = "";
      for (const arg of splitTopLevelCommas(balanced.inner)) {
        const res = evalRustStringExpr(arg);
        if (!res.ok) return { ok: false };
        combined += res.value;
      }
      return { ok: true, value: combined };
    }
  }
  return { ok: false };
}

/**
 * How many `super::` steps lead from each Rust file of a slice up to the slice's own module (`shared_in_<x>`).
 * The root files (api.rs, document.rs, boot.rs, instructions.rs) are one step below it; a file mounted with
 * `mod x;` or `#[path = "…"] mod x;` sits one step below its parent's module (plus the parent's inline depth).
 * A file the walk does not reach counts as a root file: the strictest reading.
 */
export function rustModuleLevels(rustFiles) {
  const known = new Set(rustFiles);
  const levels = new Map();
  const queue = [];
  for (const file of rustFiles) {
    if (rules().slice.logicRootFiles.has(basename(file)) && basename(dirname(file)) === "logic") { levels.set(file, 1); queue.push(file); }
  }
  while (queue.length) {
    const file = queue.shift();
    const tokens = tokenizeRust(readFileSync(file, "utf8"));
    const depths = inlineModuleDepths(tokens);
    for (let i = 0; i < tokens.length; i++) {
      if (!(tokens[i].type === "ident" && tokens[i].value === "mod" && tokens[i + 1]?.type === "ident" &&
        tokens[i + 2]?.type === "punct" && tokens[i + 2].value === ";")) continue;
      const name = tokens[i + 1].value;
      // The attributes right before the declaration (skipping a visibility) may carry the path.
      let j = i - 1;
      if (tokens[j]?.value === ")") { while (j > 0 && tokens[j].value !== "(") j--; j--; }
      if (tokens[j]?.value === "pub") j--;
      let path = null;
      while (tokens[j]?.value === "]") {
        let k = j;
        while (k > 0 && tokens[k].value !== "[") k--;
        for (let a = k; a < j; a++) {
          if (tokens[a].value === "path" && tokens[a + 1]?.value === "=" && tokens[a + 2]?.type === "string") path = tokens[a + 2].value;
        }
        j = k - 1;
        if (tokens[j]?.value === "!") j--;
        if (tokens[j]?.value === "#") j--;
      }
      const dir = dirname(file);
      const candidates = path ? [resolve(dir, path)]
        : [join(dir, `${name}.rs`), join(dir, name, "mod.rs"), join(dir, basename(file, ".rs"), `${name}.rs`)];
      const child = candidates.find((c) => known.has(c));
      if (!child) continue;
      const level = levels.get(file) + depths[i] + 1;
      if (!levels.has(child) || levels.get(child) > level) { levels.set(child, level); queue.push(child); }
    }
  }
  for (const file of rustFiles) if (!levels.has(file)) levels.set(file, 1);
  return levels;
}

/** The modules of the platform a slice may not take: the internal ones and the restricted ones the rules do not open to it. */
function closedPlatformModules(sliceId) {
  const { platformInternal, platformModulesRestricted } = rules().deps;
  const others = [...platformModulesRestricted].filter(([, ids]) => sliceId === null || !ids.has(sliceId)).map(([module]) => module);
  return new Set([...platformInternal, ...others]);
}

function validateRustFile(filePath, boundaryDir, realBoundaryDir, label, errors, { checkCrossSliceMods = true, moduleLevels = 0, sliceId = null, platformCore = false } = {}) {
  const text = readFileSync(filePath, "utf8");
  const tokens = tokenizeRust(text);

  const moduleDepth = inlineModuleDepths(tokens);
  if (checkCrossSliceMods && sliceId) {
    const inner = relative(boundaryDir, filePath).replaceAll("\\", "/");
    errors.push(...rustResourceErrors(tokens, label, rules().raw.resources, inner));
  }

  const checkRustPathValue = (kind, rawPath) => {
    if (isFrozenRead(frozenEntries, relative(frozenRoot, filePath), relative(frozenRoot, resolve(dirname(filePath), rawPath)))) return;
    if (isAbsoluteSpec(rawPath)) {
      errors.push(`${label}: absolute path in ${kind} is forbidden: ${rawPath}`);
      return;
    }
    const target = resolve(dirname(filePath), rawPath);
    // A neighbour's contract/ is public data: it may be read with include_str!/include_bytes!, never compiled in.
    const foreign = foreignSlice(target, boundaryDir);
    if (foreign && (kind === "include_str!" || kind === "include_bytes!")) {
      checkScope(foreign.from, foreign.name, label, errors);
      const contractDir = join(foreign.dir, rules().deps.contractDir);
      if (!isWithin(target, contractDir)) {
        errors.push(`${label}: reading another slice's internals ${foreign.name}: ${kind}(${rawPath})`);
        return;
      }
      let realContract = contractDir;
      try { realContract = realpathSync(contractDir); } catch { /* checked below as a missing path */ }
      checkPhysicalPath(target, contractDir, realContract, "rust", label, `${kind}(${rawPath})`, errors);
      return;
    }
    checkPhysicalPath(target, boundaryDir, realBoundaryDir, "rust", label, `${kind}(${rawPath})`, errors);
  };

  const inspectAttribute = (attrTokens) => {
    if (attrTokens.length >= 2 && attrTokens[0].type === "ident" && attrTokens[0].value === "path" &&
        attrTokens[1].type === "punct" && attrTokens[1].value === "=") {
      const expr = attrTokens.slice(2);
      const evaluated = evalRustStringExpr(expr);
      if (!evaluated.ok) {
        errors.push(`${label}: #[path = ...] must be a relative string literal`);
      } else {
        checkRustPathValue("#[path]", evaluated.value);
      }
      return;
    }
    if (attrTokens.length >= 2 && attrTokens[0].type === "ident" && attrTokens[0].value === "cfg_attr" &&
        attrTokens[1].type === "punct" && attrTokens[1].value === "(") {
      const balanced = extractBalanced(attrTokens, 1);
      if (balanced) {
        const args = splitTopLevelCommas(balanced.inner);
        for (let k = 1; k < args.length; k++) inspectAttribute(args[k]);
      }
    }
  };

  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];

    // Attributes: #[...] or #![...]
    if (tok.type === "punct" && tok.value === "#") {
      let bracketIndex = i + 1;
      if (tokens[bracketIndex]?.type === "punct" && tokens[bracketIndex].value === "!") {
        bracketIndex++;
      }
      if (tokens[bracketIndex]?.type === "punct" && tokens[bracketIndex].value === "[") {
        const balanced = extractBalanced(tokens, bracketIndex);
        if (balanced) {
          inspectAttribute(balanced.inner);
          i = balanced.endIndex;
          continue;
        }
      }
    }

    // include!, include_str!, include_bytes!
    if (tok.type === "ident" && (tok.value === "include" || tok.value === "include_str" || tok.value === "include_bytes") &&
        tokens[i + 1]?.type === "punct" && tokens[i + 1].value === "!" &&
        tokens[i + 2]?.type === "punct" && "([{".includes(tokens[i + 2].value)) {
      // Allow unqualified, ::include!, std::include!, core::include!
      const prev = tokens[i - 1];
      let isStdInclude = true;
      if (prev?.type === "punct" && prev.value === "::") {
        const prev2 = tokens[i - 2];
        if (prev2?.type === "ident" && prev2.value !== "std" && prev2.value !== "core") {
          isStdInclude = false;
        }
      } else if (prev?.type === "punct" && prev.value === ".") {
        isStdInclude = false;
      }
      if (isStdInclude) {
        const balanced = extractBalanced(tokens, i + 2);
        if (balanced) {
          const evaluated = evalRustStringExpr(balanced.inner);
          if (!evaluated.ok) {
            errors.push(`${label}: dynamic path in ${tok.value}! is forbidden`);
          } else {
            checkRustPathValue(`${tok.value}!`, evaluated.value);
          }
          i = balanced.endIndex;
          continue;
        }
      }
    }

    // Cross-slice generated module references: crate::shared_in_*, super::directions_in_*, shared_in_*::
    if (checkCrossSliceMods && tok.type === "ident" && /^(?:shared_in_|directions_in_)[a-z0-9_]+$/.test(tok.value)) {
      const prev = tokens[i - 1];
      const next = tokens[i + 1];
      const isModPath = (prev?.type === "punct" && (prev.value === "::" || prev.value === "{" || prev.value === ",")) ||
        (prev?.type === "ident" && prev.value === "use") ||
        (next?.type === "punct" && next.value === "::");
      if (isModPath) {
        errors.push(`${label}: forbidden reference to a neighbouring Rust slice: ${tok.value}`);
      }
    }
  }

  // One reader of paths for the app, platform and super rules (rust.mjs): aliases, groups and globs are resolved first.
  for (const message of rustPathErrors(tokens, { levels: moduleLevels, depths: moduleDepth, slice: checkCrossSliceMods, platformCore, closedModules: closedPlatformModules(sliceId) })) {
    errors.push(`${label}: ${message}`);
  }
}

// --- Core, Slice & Shared validation ---

// The core crate.

function validateCoreInternal(root, errors) {
  const coreRel = rules().deps.coreDir;
  const coreDir = resolve(root, coreRel);
  if (!existsSync(coreDir)) return;

  const coreStat = lstatSync(coreDir);
  if (coreStat.isSymbolicLink()) {
    errors.push(`${coreRel}: the core folder cannot be a symlink`);
    return;
  }
  const realCoreDir = realpathSync(coreDir);

  // Check core/Cargo.toml: std-only (no [dependencies]) and no path dependencies escaping core/
  const cargoPath = join(coreDir, "Cargo.toml");
  if (existsSync(cargoPath)) {
    const cargoText = readFileSync(cargoPath, "utf8");
    let section = "";
    for (const rawLine of cargoText.split(/\r?\n/)) {
      const line = rawLine.replace(/#.*$/, "").trim();
      if (!line) continue;
      const header = line.match(/^\[([^\]]+)\]$/);
      if (header) {
        section = header[1].trim();
        continue;
      }
      const match = line.match(/\bpath\s*=\s*(?:"([^"]+)"|'([^']+)')/);
      if (match) {
        const depPath = match[1] ?? match[2];
        if (isAbsoluteSpec(depPath)) {
          errors.push(`${coreRel}/Cargo.toml: absolute path in dependencies is forbidden: ${depPath}`);
        } else {
          checkPhysicalPath(resolve(coreDir, depPath), coreDir, realCoreDir, "rust", `${coreRel}/Cargo.toml`, depPath, errors);
        }
      }
      if (section === "dependencies" || section.startsWith("dependencies.")) {
        const depKey = section === "dependencies"
          ? line.match(/^([A-Za-z0-9_-]+)\s*=/)?.[1]
          : section.slice("dependencies.".length);
        if (depKey) {
          errors.push(`${coreRel}/Cargo.toml: the core must depend only on the standard library (found dependency ${depKey})`);
        }
      }
    }
  }

  const files = walkBoundary(coreDir, realCoreDir, coreRel, errors);
  for (const { fullPath, relPath } of files) {
    if (RUST_EXT.test(relPath)) {
      validateRustFile(fullPath, coreDir, realCoreDir, `${coreRel}/${relPath}`, errors, { platformCore: true });
    }
  }
}

// In a tree of any language a neighbour is recognised by the path alone: a relative path, or one through src/slices/, that
// leads to a file or folder of another slice. Only its contract/ is open; a shared slice does not look into directions/,
// a direction not into another. ts, js, rs and css have their own checks; the passport and prose may name a neighbour.
const PATH_IN_TEXT = /[\w.@~-]*(?:\/[\w.@-]*)+/g;
function neighbourPathErrors(id, root, files, errors) {
  const outside = ignored(root);
  for (const { fullPath, relPath } of files) {
    if (JS_TS_EXT.test(relPath) || RUST_EXT.test(relPath) || CSS_EXT.test(relPath) || relPath === "feature.json" || relPath.endsWith(".md") || outside(fullPath)) continue;
    const text = readFileSync(fullPath, "utf8");
    if (text.includes("\0")) continue;
    text.split("\n").forEach((line, index) => {
      for (const [written] of line.matchAll(PATH_IN_TEXT)) {
        const path = written.replace(/\.+$/, "");
        const through = path.indexOf("src/slices/");
        const full = through >= 0 ? join(root, path.slice(through)) : path.startsWith("../") || path.startsWith("./") ? resolve(dirname(fullPath), path) : null;
        const found = full && locate(relative(root, full), rulesOverride);
        if (!found || found.name === id || !existsSync(full)) continue;
        const at = `${directory(id, root, rulesOverride)}/${relPath}:${index + 1}`;
        const before = errors.length;
        checkScope(id, found.name, `${at}: ${path}`, errors);
        if (errors.length === before && found.inner !== "contract" && !found.inner.startsWith("contract/")) errors.push(`${at}: a path into slice ${found.name} outside its contract/: ${path}`);
      }
    });
  }
}

function validateSliceInternal(id, root, policy, errors) {
  const sliceRel = directory(id, root, rulesOverride);
  const sliceDir = resolve(root, sliceRel);
  if (!existsSync(sliceDir)) {
    errors.push(`${id}: slice folder not found (${sliceRel})`);
    return;
  }
  const sliceStat = lstatSync(sliceDir);
  if (sliceStat.isSymbolicLink()) {
    errors.push(`${id}: the slice folder cannot be a symlink`);
    return;
  }
  const realSliceDir = realpathSync(sliceDir);

  const metaPath = join(sliceDir, "feature.json");
  if (!existsSync(metaPath)) {
    errors.push(`${id}: feature.json is missing`);
  } else {
    const meta = JSON.parse(readFileSync(metaPath, "utf8"));
    if (meta.id !== id) errors.push(`${sliceRel}: path does not match id ${meta.id}`);
    if (!Array.isArray(meta.acceptance) || !meta.acceptance.length ||
        meta.acceptance.some(s => typeof s !== "string" || !s.trim())) {
      errors.push(`${id}: fill in acceptance`);
    }
  }

  const files = walkBoundary(sliceDir, realSliceDir, id, errors);
  // In a tree of any language a slice of only its passport waits for no test; code or a screen does.
  const built = !rules().open || files.some((f) => /^(?:logic|ui)[\\/]/.test(f.relPath));
  // Rust keeps its tests in the file of the code, so there the word in the file counts.
  const inline = (f) => rules().open && RUST_EXT.test(f.relPath) && /#\[(?:cfg\()?test\b/.test(readFileSync(f.fullPath, "utf8"));
  if (built && !files.some((f) => rules().slice.testFile.test(f.relPath) || inline(f))) {
    errors.push(`${id}: the slice has no test`);
  }

  if (rules().open) neighbourPathErrors(id, root, files, errors);

  const levels = rustModuleLevels(files.filter((f) => RUST_EXT.test(f.relPath)).map((f) => f.fullPath));
  for (const { fullPath, relPath } of files) {
    const label = `${id}/${relPath}`;
    if (JS_TS_EXT.test(relPath)) {
      const text = readFileSync(fullPath, "utf8");
      errors.push(...clientResourceErrors(label, text, rules().raw.resources, relPath));
      for (const ref of collectJsTsReferences(fullPath, text)) {
        validateSliceJsTsSpecifier(ref, fullPath, sliceDir, realSliceDir, policy, label, errors);
      }
    } else if (CSS_EXT.test(relPath)) {
      const text = readFileSync(fullPath, "utf8");
      for (const ref of collectCssReferences(text)) {
        validateSliceCssSpecifier(ref, fullPath, sliceDir, realSliceDir, policy, label, errors);
      }
    } else if (RUST_EXT.test(relPath)) {
      validateRustFile(fullPath, sliceDir, realSliceDir, label, errors, {
        moduleLevels: levels.get(fullPath), sliceId: id,
      });
    }
  }
}

function isSliceRepoPath(relToRoot) {
  const normalized = relToRoot.replace(/\\/g, "/").replace(/^\/+/, "");
  return locate(normalized) !== null;
}

function validateSharedInternal(root, errors) {
  const absRoot = resolve(root);
  const realRoot = realpathSync(absRoot);

  // 1. Disallow loose code files, index/registry files, and symlinks inside the slices container
  const checkContainer = (relContainer, { allowDirsOnly = true } = {}) => {
    const dir = resolve(absRoot, relContainer);
    if (!existsSync(dir)) return;
    if (lstatSync(dir).isSymbolicLink()) {
      errors.push(`${relContainer}: the folder cannot be a symlink`);
      return;
    }
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (entry.name.startsWith(".")) continue;
      const fullPath = join(dir, entry.name);
      const relPath = `${relContainer}/${entry.name}`;
      const st = lstatSync(fullPath);
      if (st.isSymbolicLink()) {
        errors.push(`${relPath}: a symlink in the slices root is forbidden`);
        continue;
      }
      if (st.isFile()) {
        if (REGISTRY_FILE.test(entry.name) || (allowDirsOnly && CODE_EXT.test(entry.name))) {
          errors.push(`${relPath}: a common index or registry of slices is forbidden`);
        }
      }
    }
  };

  // The container of the canonical slices holds folders only.
  checkContainer(rules().slice.root);

  // 2. Shared client code: the platform layer.
  const shared = rules().deps.containers.map((rel) => ({ rel, exclude: new Set() }))
    .filter(({ rel }) => existsSync(resolve(absRoot, rel)));
  const sharedFiles = [];
  for (const { rel, exclude } of shared) {
    const dir = resolve(absRoot, rel);
    if (lstatSync(dir).isSymbolicLink()) {
      errors.push(`${rel}: the folder cannot be a symlink`);
      continue;
    }
    const real = realpathSync(dir);
    for (const file of walkBoundary(dir, real, rel, errors, { excludeDirs: exclude })) {
      sharedFiles.push({ ...file, base: rel, boundaryDir: dir, realBoundaryDir: real });
    }
  }

  const pointsToSlice = (rawSpec, filePath) => {
    const clean = stripQueryHash(rawSpec);
    if (clean.startsWith("/")) {
      return isSliceRepoPath(clean);
    }
    if (clean === "." || clean === ".." || clean.startsWith("./") || clean.startsWith("../")) {
      const target = resolve(dirname(filePath), clean);
      const relToRoot = relative(absRoot, target);
      if (isSliceRepoPath(relToRoot)) return true;
      const found = resolveCandidateFile(target, "ts");
      if (found) {
        try {
          const realFound = realpathSync(found);
          if (isSliceRepoPath(relative(realRoot, realFound))) return true;
        } catch {
          // Ignore broken symlinks (already reported by walkBoundary).
        }
      }
      return false;
    }
    return isSliceRepoPath(clean);
  };

  for (const { fullPath, relPath, base, boundaryDir, realBoundaryDir } of sharedFiles) {
    const label = `${base}/${relPath}`;
    try {
      const realFile = realpathSync(fullPath);
      if (isSliceRepoPath(relative(realRoot, realFile))) {
        errors.push(`${label}: a symlink in a shared module points to a slice`);
        continue;
      }
    } catch {
      continue;
    }
    if (REGISTRY_FILE.test(basename(relPath))) {
      errors.push(`${label}: a common index or export registry is forbidden`);
    }
    if (JS_TS_EXT.test(relPath)) {
      const text = readFileSync(fullPath, "utf8");
      for (const ref of collectJsTsReferences(fullPath, text)) {
        // Dynamic convention-based import.meta.glob with wildcard is allowed in shell
        if (ref.kind === "import-meta-glob" && /[*?[{]/.test(ref.spec)) continue;
        if (pointsToSlice(ref.spec, fullPath)) {
          errors.push(`${label}: a shared module must not statically import a slice: ${ref.spec}`);
        }
      }
    } else if (CSS_EXT.test(relPath)) {
      const text = readFileSync(fullPath, "utf8");
      for (const ref of collectCssReferences(text)) {
        if (pointsToSlice(ref.spec, fullPath)) {
          errors.push(`${label}: shared CSS must not reference a slice: ${ref.spec}`);
        }
      }
    } else if (RUST_EXT.test(relPath)) {
      validateRustFile(fullPath, boundaryDir, realBoundaryDir, label, errors);
    }
  }
}

// Known deviations (standard/frozen.json) of the tree being checked; set at the start of each run.
let frozenEntries = [];
let frozenRoot = ".";

// The edges A → B of slices that import each other's public entry (collected while the slices are checked). Imports of contract/ only
// are data and types, not a dependency of behaviour: they are no edges. A ring of slices is an error (rules.json: sliceCycles).
const sliceEdges = new Set();

// Callers are a permission list, not reverse dependencies. A build may intentionally omit a caller.
function operationContract(file, label, errors) {
  if (!existsSync(file)) return null;
  let contract;
  try {
    contract = JSON.parse(readFileSync(file, "utf8"));
  } catch {
    errors.push(`${label}: cannot read the operations contract`);
    return null;
  }
  if (!contract || typeof contract !== "object" || Array.isArray(contract)) {
    errors.push(`${label}: expected an object of operations`);
    return null;
  }
  const methods = new Map();
  for (const [op, rule] of Object.entries(contract)) {
    const callers = rule?.callers;
    if (!Array.isArray(callers) || !callers.length || new Set(callers).size !== callers.length
      || callers.some((id) => typeof id !== "string" || !rules().slice.idPattern.test(id))) {
      errors.push(`${label}: ${op} requires callers with unique full slice IDs`);
      continue;
    }
    const actors = rule.serviceActors === undefined ? {} : rule.serviceActors;
    if (!actors || typeof actors !== "object" || Array.isArray(actors)
      || Object.entries(actors).some(([id, actor]) => !callers.includes(id) || typeof actor !== "string" || !actor.trim())) {
      errors.push(`${label}: ${op} has serviceActors wrongly bound to callers`);
    }
    if (rule.returns !== undefined && !["dir", "json"].includes(rule.returns)) {
      errors.push(`${label}: ${op} has an unknown response shape`);
    }
    methods.set(op, { callers, dir: rule.returns === "dir" });
  }
  return methods;
}

function checkOperationAccess(methods, owner, name, caller, dir, at, errors) {
  const file = `contract/${rules().deps.operations.file}`;
  if (!methods) return errors.push(`${at}: slice ${owner} has no ${file} (call of ${name ?? "by name"})`);
  if (name !== null && !methods.has(name)) return errors.push(`${at}: operation ${name} is not in ${file} of slice ${owner}`);
  // Wrappers may pass several names. The server authorizes the actual operation again on every request.
  const options = name === null ? [...methods.values()] : [methods.get(name)];
  if (!options.some((m) => m.dir === dir && m.callers.includes(caller))) {
    errors.push(`${at}: ${caller} is not allowed to call ${owner} / ${name ?? "by name"} through ${dir ? "open" : "call"}`);
  }
}

function operationUses(tokens, spec) {
  return [spec.path, spec.openPath].flatMap((path) =>
    resolvedUses(tokens, path).map((hit) => ({ ...hit, path, dir: path === spec.openPath })));
}

// Both forms of operation dispatch count toward the graph, including imports under a local alias.
function validateOperationCalls(root, ids, errors, selected = ids) {
  const spec = rules().deps.operations;
  if (!spec) return;
  const dirOf = (id) => directory(id, root, rulesOverride);
  const byId = new Set(ids);
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => (entry.isDirectory() ? (["node_modules", "tests"].includes(entry.name) ? [] : walk(join(dir, entry.name))) : entry.name.endsWith(".rs") ? [join(dir, entry.name)] : []));
  const contracts = new Map();
  const declared = (id) => {
    if (!contracts.has(id)) {
      const file = join(dirOf(id), rules().deps.contractDir, spec.file);
      contracts.set(id, operationContract(join(root, file), file, errors));
    }
    return contracts.get(id);
  };
  for (const id of selected) declared(id);
  for (const id of selected) {
    const name = id;
    const sliceDir = join(root, dirOf(id));
    if (!existsSync(sliceDir)) continue;
    for (const file of walk(sliceDir)) {
      const tokens = tokenizeRust(readFileSync(file, "utf8"));
      const label = relative(root, file).replace(/\\/g, "/");
      const consts = new Map();
      tokens.forEach((token, i) => { if (token.value === "const" && tokens[i + 1]?.type === "ident") { const eq = tokens.findIndex((other, j) => j > i && other.value === "=" ); if (eq > 0 && tokens[eq + 1]?.type === "string" && tokens[eq + 2]?.value === ";") consts.set(tokens[i + 1].value, tokens[eq + 1].value); } });
      for (const hit of operationUses(tokens, spec)) {
        const at = `${label}:${tokens[hit.at].line}`;
        if (!hit.called) { errors.push(`${at}: operation call used as a value without a call: ${hit.path.join("::")} cannot be taken as a value`); continue; }
        const args = [[]];
        let depth = 0;
        for (let j = hit.last + 2; j < tokens.length; j++) {
          const value = tokens[j].value;
          if (tokens[j].type === "punct" && "([{".includes(value)) depth++;
          if (tokens[j].type === "punct" && ")]}".includes(value)) { if (depth === 0) break; depth--; }
          if (depth === 0 && value === "," && tokens[j].type === "punct") args.push([]); else args.at(-1).push(tokens[j]);
        }
        const first = args[spec.ownerArg] ?? [];
        if (args.length <= Math.max(spec.ownerArg, spec.opArg) || !first.length) { errors.push(`${at}: operation call not parsed: at least ${Math.max(spec.ownerArg, spec.opArg) + 1} arguments expected`); continue; }
        const ownerId = first.length === 1 && first[0].type === "string" ? first[0].value : consts.get(first.at(-1)?.value);
        if (ownerId === undefined) { errors.push(`${at}: the operation owner ${first.map((x) => x.value).join("")} is not given as a string in this file`); continue; }
        const ownerName = ownerId;
        checkScope(id, ownerId, at, errors);
        if (!byId.has(ownerId)) { errors.push(`${at}: operation call on a non-existent owner ${ownerId}`); continue; }
        if (ownerName !== name) sliceEdges.add(`${name}\0${ownerName}`);
        const op = args[spec.opArg]?.length === 1 && args[spec.opArg][0].type === "string" ? args[spec.opArg][0].value : null;
        checkOperationAccess(declared(ownerId), ownerName, op, id, hit.dir, at, errors);
      }
    }
  }
}
function validateSliceCycles(errors) {
  if (!rules().deps.sliceCycles) return;
  const graph = new Map();
  for (const edge of sliceEdges) { const [from, to] = edge.split("\0"); if (!graph.has(from)) graph.set(from, []); graph.get(from).push(to); }
  const state = new Map();
  const stack = [];
  const found = new Set();
  const visit = (node) => {
    state.set(node, 1); stack.push(node);
    for (const next of (graph.get(node) ?? []).sort()) {
      if (state.get(next) === 1) {
        const ring = stack.slice(stack.indexOf(next));
        const first = ring.indexOf([...ring].sort()[0]);
        found.add([...ring.slice(first), ...ring.slice(0, first), ring[first]].join(" → "));
      } else if (!state.get(next)) visit(next);
    }
    stack.pop(); state.set(node, 2);
  };
  for (const node of [...graph.keys()].sort()) if (!state.get(node)) visit(node);
  for (const ring of found) errors.push(`slice cycle (public entries and operation calls): ${ring}`);
}

function resolveSpecTarget(file, clean) {
  if (clean.startsWith("file://")) {
    try { return { target: resolve(fileURLToPath(clean)), invalidFileUrl: false }; } catch { return { target: null, invalidFileUrl: true }; }
  }
  if (isAbsolute(clean) || /^[A-Za-z]:[\\/]/.test(clean)) return { target: resolve(clean), invalidFileUrl: false };
  if (clean === "." || clean === ".." || clean.startsWith("./") || clean.startsWith("../")) {
    return { target: resolve(dirname(file), clean), invalidFileUrl: false };
  }
  return { target: null, invalidFileUrl: false };
}

// Self-canon for standard/ (no exemption for checkers or generator): non-test files inside standard/
// must never import code from src/ (slices, app, platform) or escape the repository root
// via relative paths, absolute paths, or file:// URLs.
function validateStandardSelf(absRoot, errors) {
  const stdDir = resolve(absRoot, "standard");
  if (!existsSync(stdDir)) return;
  const srcDir = resolve(absRoot, "src");
  const walk = (dir) => {
    const out = [];
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== "template" && entry.name !== "node_modules") out.push(...walk(full));
      } else if (JS_TS_EXT.test(entry.name) && !/\.test\.[cm]?[tj]sx?$/.test(entry.name)) {
        out.push(full);
      }
    }
    return out;
  };
  for (const file of walk(stdDir)) {
    const rel = relative(absRoot, file).replace(/\\/g, "/");
    for (const ref of collectJsTsReferences(file, readFileSync(file, "utf8"))) {
      if (ref.kind === "new-url") continue;
      const clean = stripQueryHash(ref.spec);
      const { target, invalidFileUrl } = resolveSpecTarget(file, clean);
      if (invalidFileUrl) {
        errors.push(`${rel}: invalid file:// import in standard/ is forbidden (${ref.spec})`);
        continue;
      }
      if (!target) continue;
      if (isWithin(target, srcDir)) {
        errors.push(`${rel}: a standard/ control tool cannot import product code (${ref.spec})`);
      } else if (!isWithin(target, absRoot)) {
        errors.push(`${rel}: standard/ import leaves the repository (${ref.spec})`);
      }
    }
  }
}

function isAllowedHostSliceInner(inner, contractDir) {
  return inner === "ui/web" || inner === "ui/web/index" || inner === "ui/web/view"
    || inner === contractDir || inner.startsWith(`${contractDir}/`);
}

// Self-canon for the app host (src/app/*): host JS/TS files (outside tests) reach slices only through their public
// entry (ui/web, ui/web/index, ui/web/view) or contract/, never internal modules.
function validateHostWebInternal(absRoot, errors) {
  const hostDir = resolve(absRoot, "src/app");
  if (!existsSync(hostDir)) return;
  const slicesDir = resolve(absRoot, rules().slice.root);
  const contractDir = rules().deps.contractDir;
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name)).flatMap((entry) => {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "target" || entry.name === "node_modules" ? [] : walk(full);
    return JS_TS_EXT.test(entry.name) && !/\.test\.[cm]?[tj]sx?$/.test(entry.name) ? [full] : [];
  });
  for (const file of walk(hostDir)) {
    const rel = relative(absRoot, file).replace(/\\/g, "/");
    for (const ref of collectJsTsReferences(file, readFileSync(file, "utf8"))) {
      if (ref.isTypeOnly) continue;
      const clean = stripQueryHash(ref.spec);
      const { target, invalidFileUrl } = resolveSpecTarget(file, clean);
      if (invalidFileUrl) {
        errors.push(`${rel}: invalid file:// import in the host is forbidden (${ref.spec})`);
        continue;
      }
      if (!target || !isWithin(target, slicesDir)) continue;
      const slice = locate(relative(absRoot, target), rules().raw);
      if (!slice) {
        if (rules().open && ref.kind === "new-url" && rel === "src/app/web/vite.config.ts" && target === slicesDir) continue;
        if (ref.kind !== "import-meta-glob") errors.push(`${rel}: path outside the slice address: ${ref.spec}`);
        continue;
      }
      const sliceName = slice.name;
      const inner = slice.inner.replace(/\.(?:tsx?|jsx?|mjs|cjs)$/, "");
      // Without a screen there is no client entry: the application of an open tree wires the logic itself.
      if (!isAllowedHostSliceInner(inner, contractDir) && !(rules().open && inner.startsWith("logic/"))) {
        errors.push(`${rel}: the host imports an internal slice module ${sliceName}: ${ref.spec} (allowed: ui/web/index, view, ${contractDir}/ and type)`);
      }
    }
  }
}

// Self-canon for the Rust host composition crate (src/app/server/src/*): non-test code must not bypass build.rs
// composition via direct `#[path]`, `cfg_attr(path)` or `include*!` pointing into `src/slices/`, and must not serve a
// slice's own route: `/api/<slice id>` and everything under it belongs to that slice's `logic/api.rs`.
// Other host apps (such as `src/app/cli/` for the `command` kind) are intentionally outside this rule.
function validateHostRustInternal(absRoot, errors) {
  const serverSrc = resolve(absRoot, "src/app/server/src");
  if (!existsSync(serverSrc)) return;
  const slicesDir = resolve(absRoot, rules().slice.root);
  const endpoints = discover(absRoot, rulesOverride).map((id) => [id, `/api/${id}`]);
  const sliceOfRoute = (text) => endpoints.find(([, base]) => text === base || text.startsWith(`${base}/`))?.[0];
  const walk = (dir) => readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name)).flatMap((entry) => {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "target" ? [] : walk(full);
    return RUST_EXT.test(entry.name) && !/(?:^|\/)tests?\.rs$|_tests\.rs$/.test(entry.name) ? [full] : [];
  });
  for (const file of walk(serverSrc)) {
    const rel = relative(absRoot, file).replace(/\\/g, "/");
    const tokens = tokenizeRust(readFileSync(file, "utf8"));
    const testSpans = rustTestSpans(tokens);
    const inTest = (idx) => testSpans.some(([from, to]) => idx >= from && idx <= to);
    for (let i = 0; i < tokens.length; i++) {
      if (inTest(i)) continue;
      const owner = tokens[i].type === "string" ? sliceOfRoute(tokens[i].value) : undefined;
      if (owner) {
        errors.push(`${rel}:${tokens[i].line ?? 1}: the server host serves a route of slice ${owner} itself: ${tokens[i].value} (slice routes belong in its logic/api.rs)`);
        continue;
      }
      let targetStr = null;
      let label = null;
      if (tokens[i].type === "ident" && tokens[i].value === "path" && !tokens[i].raw && tokens[i + 1]?.value === "=" && tokens[i + 2]?.type === "string") {
        targetStr = tokens[i + 2].value;
        label = "#[path]";
      } else if (
        tokens[i].type === "ident"
        && ["include", "include_str", "include_bytes"].includes(tokens[i].value)
        && tokens[i + 1]?.value === "!"
        && ["(", "[", "{"].includes(tokens[i + 2]?.value)
        && tokens[i + 3]?.type === "string"
      ) {
        targetStr = tokens[i + 3].value;
        label = `${tokens[i].value}!`;
      }
      if (!targetStr) continue;
      const resolved = resolve(dirname(file), targetStr);
      if (isWithin(resolved, slicesDir) || /(?:^|\/)src\/slices\//.test(targetStr.replace(/\\/g, "/"))) {
        errors.push(`${rel}:${tokens[i].line ?? 1}: the server host bypasses build.rs through ${label} in ${targetStr}`);
      }
    }
  }
}

export function validateBoundaries(targets, { root = ".", rules: override } = {}) {
  if (!targets || !targets.length) return;
  const absRoot = resolve(root);
  R = rulesFor(absRoot, { rules: override });
  rulesOverride = override ?? null;
  const policy = loadPolicy(absRoot);
  const errors = [];
  frozenEntries = loadFrozen(absRoot);
  frozenRoot = absRoot;
  sliceEdges.clear();

  if (targets[0] === "core") {
    validateCoreInternal(absRoot, errors);
  } else if (targets[0] === "all") {
    errors.push(...targetBranchErrors({ root: absRoot, rules: override }));
    validateStandardSelf(absRoot, errors);
    validateHostWebInternal(absRoot, errors);
    validateHostRustInternal(absRoot, errors);
    validateCoreInternal(absRoot, errors);
    validateSharedInternal(absRoot, errors);
    const ids = discover(absRoot, rulesOverride);
    for (const id of ids) validateSliceInternal(id, absRoot, policy, errors);
    validateOperationCalls(absRoot, ids, errors);
    validateSliceCycles(errors);
  } else {
    for (const id of targets) validateSliceInternal(id, absRoot, policy, errors);
    validateOperationCalls(absRoot, sliceFolders(absRoot, rulesOverride), errors, targets);
  }

  if (errors.length) {
    throw new Error(errors.join("\n"));
  }
}

export function validateSlice(id, options) {
  validateBoundaries([id], options);
}

export function validateCore(options) {
  validateBoundaries(["core"], options);
}
