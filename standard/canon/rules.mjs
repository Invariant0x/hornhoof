import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// The one source of the canon's rules is standard/canon/rules.json. The checks, the generator and the memo read it
// through this module and keep no path list of their own. A project names its kind in project.json; there is no default.
export const RULES_FILE = join(dirname(fileURLToPath(import.meta.url)), "rules.json");
export const PROJECT_FILE = "project.json";
const PROJECT_ID = /^p-[a-z0-9]+(?:-[a-z0-9]+)*-[0-9a-f]{6}$/;

export class CanonSourceError extends Error {}

const is = {
  str: (v) => typeof v === "string" && v.trim() !== "",
  obj: (v) => v !== null && typeof v === "object" && !Array.isArray(v),
};

/** Schema errors of a parsed rules file: `[ "<path in the file>: <what is wrong>" ]`. */
export function validateRules(raw) {
  const errors = [];
  const at = (path, message) => errors.push(`${path}: ${message}`);
  const object = (value, path, known) => {
    if (!is.obj(value)) { at(path, "ожидается объект"); return false; }
    for (const key of Object.keys(value)) if (known && !known.includes(key)) at(`${path}.${key}`, "неизвестный ключ");
    return true;
  };
  const strings = (value, path, { unique = true, empty = false } = {}) => {
    if (!Array.isArray(value) || (!empty && !value.length)) { at(path, "ожидается непустой список строк"); return; }
    const seen = new Set();
    value.forEach((item, i) => {
      if (!is.str(item)) at(`${path}[${i}]`, "ожидается непустая строка");
      else if (unique && seen.has(item)) at(`${path}[${i}]`, `повтор «${item}»`);
      else seen.add(item);
    });
  };
  const regex = (value, path) => {
    if (!is.str(value)) { at(path, "ожидается регулярное выражение строкой"); return; }
    try { new RegExp(value); } catch { at(path, `не компилируется: ${value}`); }
  };
  const template = (value, path) => {
    if (!is.str(value)) { at(path, "ожидается путь-шаблон строкой"); return; }
    if (value.startsWith("/") || value.includes("..") || /[^\w./{}<>-]/.test(value.replaceAll("{target}", "").replaceAll("{name}", ""))) at(path, `недопустимый путь «${value}»`);
  };

  if (!object(raw, "$", ["version", "kinds", "slices", "root", "nodes", "dependencies", "ownership", "sources", "release", "layout", "history", "quality", "resources"])) return errors;
  const resourceKeys = ["testModules", "testFeatures", "compileEnv", "rustDatabase", "rustFiles", "rustEnv", "jsDrivers"];
  if (object(raw.resources, "$.resources", resourceKeys))
    for (const key of resourceKeys) strings(raw.resources[key], "$.resources." + key);
  const metrics = ["fileLines", "testFileLines", "functionLines", "testFunctionLines",
    "functionComplexity", "functionNesting", "duplicateMinTokens", "duplicateMinLines"];
  if (object(raw.quality, "$.quality", ["thresholds", "readability", "crossOwnerCopies"])) {
    if (object(raw.quality.thresholds, "$.quality.thresholds", metrics)) {
      for (const name of metrics) {
        const value = raw.quality.thresholds[name];
        if (!Number.isSafeInteger(value) || value < 1) at("$.quality.thresholds." + name, "нужно положительное целое");
      }
    }
    if (raw.quality.readability !== "report") at("$.quality.readability", "поддерживается report");
    if (raw.quality.crossOwnerCopies !== "block") at("$.quality.crossOwnerCopies", "копии между владельцами должны блокировать");
  }
  if (raw.version !== 2) at("$.version", "поддерживается версия 2");
  const sections = ["root", "nodes", "dependencies", "ownership", "sources"];
  for (const name of sections) object(raw[name], `$.${name}`);
  if (object(raw.slices, "$.slices", ["root", "id", "crossScope"])) {
    template(raw.slices.root, "$.slices.root");
    if (raw.slices.crossScope !== "to-common-only") at("$.slices.crossScope", "между областями разрешён только переход в общую область");
    if (object(raw.slices.id, "$.slices.id", ["scopes", "slug", "maxSegment"])) {
      strings(raw.slices.id.scopes, "$.slices.id.scopes"); regex(raw.slices.id.slug, "$.slices.id.slug");
      const names = raw.slices.id.scopes;
      if (!Array.isArray(names) || names.length !== 2 || !/^[a-z][a-z0-9-]*$/.test(names[0]) ||
          !/^[a-z][a-z0-9-]*\/<slug>$/.test(names[1]) || names[0] === names[1].split("/")[0]) {
        at("$.slices.id.scopes", "нужны две разные области, вторая с сегментом <slug>");
      }
      if (!Number.isInteger(raw.slices.id.maxSegment) || raw.slices.id.maxSegment < 1) at("$.slices.id.maxSegment", "ожидается целое > 0");
    }
  }
  if (!object(raw.kinds, "$.kinds") || !Object.keys(raw.kinds).length) at("$.kinds", "нужен хотя бы один вид проекта");
  for (const [kind, spec] of Object.entries(raw.kinds ?? {})) {
    const path = `$.kinds.${kind}`;
    if (!/^[a-z][a-z0-9-]*$/.test(kind)) at(path, "имя вида: строчные буквы, цифры, дефис");
    if (!object(spec, path, ["title", "root", "tree", "dependencies", "ownership", "sources", "targets", "generate", "notChecked", "branches"])) continue;
    if (!is.str(spec.title)) at(`${path}.title`, "ожидается название");
    for (const [key, section] of [["root", "root"], ["tree", "nodes"], ["dependencies", "dependencies"], ["ownership", "ownership"], ["sources", "sources"]]) {
      if (!is.str(spec[key])) at(`${path}.${key}`, "ожидается имя набора");
      else if (!is.obj(raw[section]) || !(spec[key] in raw[section])) at(`${path}.${key}`, `набор «${spec[key]}» не найден в $.${section}`);
    }
    if (spec.branches !== undefined && object(spec.branches, `${path}.branches`, ["paths", "shared"])) {
      strings(spec.branches.paths, `${path}.branches.paths`);
      for (const [i, branch] of (Array.isArray(spec.branches.paths) ? spec.branches.paths : []).entries()) if (!is.str(branch) || !branch.endsWith("{target}") || branch.split("{target}").length !== 2) at(`${path}.branches.paths[${i}]`, "ожидается путь, оканчивающийся на «{target}»");
      if (spec.branches.shared !== undefined && object(spec.branches.shared, `${path}.branches.shared`, ["name", "min"]) && (!is.str(spec.branches.shared.name) || !Number.isInteger(spec.branches.shared.min) || spec.branches.shared.min < 2)) at(`${path}.branches.shared`, "ожидается {name, min ≥ 2}");
    }
    if (!is.str(spec.notChecked)) at(`${path}.notChecked`, "назовите, что генерация не проверяет");
    strings(spec.targets, `${path}.targets`, { empty: true });
    if (!Array.isArray(spec.generate)) at(`${path}.generate`, "ожидается список создаваемых файлов");
    else spec.generate.forEach((entry, i) => {
      const p = `${path}.generate[${i}]`;
      if (!object(entry, p, ["path", "template", "role", "target"])) return;
      template(entry.path, `${p}.path`); template(entry.template, `${p}.template`);
      if (!is.str(entry.role)) at(`${p}.role`, "роль не заполнена");
      if (entry.target !== undefined && !(spec.targets ?? []).includes(entry.target)) at(`${p}.target`, `цель «${entry.target}» не входит в targets вида`);
    });
  }
  for (const [name, set] of Object.entries(raw.root ?? {})) {
    const path = `$.root.${name}`;
    if (!object(set, path, ["files", "dirs", "documents", "products", "deprecated"])) continue;
    strings(set.files, `${path}.files`); strings(set.dirs, `${path}.dirs`); strings(set.documents, `${path}.documents`); strings(set.products, `${path}.products`);
    for (const doc of set.documents ?? []) if (!(set.files ?? []).includes(doc)) at(`${path}.documents`, `«${doc}» не входит в files`);
    if (object(set.deprecated, `${path}.deprecated`, ["mentions", "moved"])) {
      strings(set.deprecated.mentions, `${path}.deprecated.mentions`, { empty: true });
      if (object(set.deprecated.moved, `${path}.deprecated.moved`)) for (const [from, to] of Object.entries(set.deprecated.moved)) template(to, `${path}.deprecated.moved.${from}`);
    }
  }
  for (const [name, set] of Object.entries(raw.nodes ?? {})) {
    const path = `$.nodes.${name}`;
    if (!object(set, path, ["tree", "places", "memo", "scanned", "bannedNames", "server", "slice", "decisions"])) continue;
    if (object(set.tree, `${path}.tree`)) {
      if (!Array.isArray(set.tree[""])) at(`${path}.tree[""]`, "нужен список папок src");
      for (const [parent, children] of Object.entries(set.tree)) strings(children, `${path}.tree["${parent}"]`, { empty: true });
    }
    if (object(set.places, `${path}.places`)) for (const [key, place] of Object.entries(set.places)) {
      if (object(place, `${path}.places.${key}`, ["place", "role"])) { if (!is.str(place.place)) at(`${path}.places.${key}.place`, "ожидается адрес"); if (!is.str(place.role)) at(`${path}.places.${key}.role`, "роль не заполнена"); }
    }
    if (object(set.memo, `${path}.memo`)) for (const [file, section] of Object.entries(set.memo)) if (!["places", "boundaries", "map"].includes(section)) at(`${path}.memo.${file}`, "раздел памятки: places, boundaries или map");
    strings(set.scanned, `${path}.scanned`); strings(set.bannedNames, `${path}.bannedNames`);
    if (object(set.server, path + ".server", ["forbiddenRuleFiles"]))
      regex(set.server.forbiddenRuleFiles, path + ".server.forbiddenRuleFiles");
    if (object(set.decisions, `${path}.decisions`, ["extensions", "role"])) { strings(set.decisions.extensions, `${path}.decisions.extensions`); if (!is.str(set.decisions.role)) at(`${path}.decisions.role`, "роль не заполнена"); }
    const slice = set.slice;
    if (object(slice, `${path}.slice`, ["nodes", "bannedNames", "viewModule", "logicRootFiles", "template", "templateDir", "testFiles", "each", "screen"])) {
      if (slice.screen !== undefined && object(slice.screen, `${path}.slice.screen`, ["flag", "file", "test"])) {
        for (const key of ["flag", "file", "test"]) template(slice.screen[key], `${path}.slice.screen.${key}`);
        for (const key of ["file", "test"]) {
          if (!slice.template?.includes?.(slice.screen[key])) at(`${path}.slice.screen.${key}`, "файла нет в шаблоне");
        }
      }
      if (object(slice.nodes, `${path}.slice.nodes`)) for (const [node, spec] of Object.entries(slice.nodes)) {
        const p = `${path}.slice.nodes.${node}`;
        if (!object(spec, p, ["kind", "place", "role", "required", "requiredFiles", "targets", "each"])) continue;
        if (!["file", "dir"].includes(spec.kind)) at(`${p}.kind`, "file или dir");
        if (!is.str(spec.place)) at(`${p}.place`, "ожидается адрес"); if (!is.str(spec.role)) at(`${p}.role`, "роль не заполнена");
        if (spec.required !== undefined && !is.str(spec.required)) at(`${p}.required`, "ожидается причина обязательности");
        if (spec.requiredFiles !== undefined && object(spec.requiredFiles, `${p}.requiredFiles`)) for (const [file, why] of Object.entries(spec.requiredFiles)) { template(file, `${p}.requiredFiles.${file}`); if (!is.str(why)) at(`${p}.requiredFiles.${file}`, "ожидается причина"); }
        if (spec.targets !== undefined) strings(spec.targets, `${p}.targets`);
        if (spec.each !== undefined && spec.each !== "targets") at(`${p}.each`, "допустимо только «targets»");
      }
      strings(slice.bannedNames, `${path}.slice.bannedNames`); strings(slice.logicRootFiles, `${path}.slice.logicRootFiles`, { empty: true }); strings(slice.template, `${path}.slice.template`, { empty: true });
      regex(slice.testFiles, `${path}.slice.testFiles`); template(slice.templateDir, `${path}.slice.templateDir`);
      if (!is.str(slice.viewModule)) at(`${path}.slice.viewModule`, "ожидается путь");
    }
  }
  for (const [name, set] of Object.entries(raw.dependencies ?? {})) {
    const path = `$.dependencies.${name}`;
    if (!object(set, path, ["publicImports", "contractAlias", "foreignSlice", "platformModulesForSlices", "platformModulesRestricted", "platformInternal", "coreDir", "containers", "engineCore", "sliceCycles", "operations"])) continue;
    strings(set.publicImports, `${path}.publicImports`, { empty: true }); strings(set.platformModulesForSlices, `${path}.platformModulesForSlices`, { empty: true });
    if (object(set.platformModulesRestricted, `${path}.platformModulesRestricted`)) for (const [module, ids] of Object.entries(set.platformModulesRestricted)) { strings(ids, `${path}.platformModulesRestricted.${module}`, { empty: true }); if (set.platformModulesForSlices?.includes(module)) at(`${path}.platformModulesRestricted.${module}`, "модуль уже открыт всем срезам"); } strings(set.containers, `${path}.containers`, { empty: true }, { empty: true });
    strings(set.platformInternal, path + ".platformInternal", { empty: true });
    const services = [...(Array.isArray(set.platformInternal) ? set.platformInternal : []),
      ...(Array.isArray(set.platformModulesForSlices) ? set.platformModulesForSlices : []),
      ...Object.keys(set.platformModulesRestricted ?? {})];
    if (new Set(services).size !== services.length || services.some((m) => !/^[a-z][a-z0-9_]*$/.test(m)))
      at(path, "у модуля платформы должен быть один уровень доступа и допустимое имя");
    if (Array.isArray(raw.resources?.testModules) && services.some((m) => raw.resources.testModules.includes(m)))
      at(path, "модуль тестов нельзя разрешать в рабочем коде");
    if (set.engineCore !== undefined && object(set.engineCore, `${path}.engineCore`, ["dir", "contract", "noImportFrom", "boundary"])) {
      template(set.engineCore.dir, `${path}.engineCore.dir`); template(set.engineCore.contract, `${path}.engineCore.contract`); strings(set.engineCore.noImportFrom, `${path}.engineCore.noImportFrom`);
      if (!is.str(set.engineCore.boundary)) at(`${path}.engineCore.boundary`, "назовите границу проверки честно");
    }
    if (set.operations !== undefined && object(set.operations, `${path}.operations`, ["path", "openPath", "file", "ownerArg", "opArg"])) {
      strings(set.operations.path, `${path}.operations.path`); if (Array.isArray(set.operations.path) && set.operations.path.length < 2) at(`${path}.operations.path`, "ожидается полный путь функции: крейт, модуль, имя");
      strings(set.operations.openPath, `${path}.operations.openPath`);
      if (Array.isArray(set.operations.openPath) && set.operations.openPath.length < 2) at(`${path}.operations.openPath`, "ожидается путь вызова выдачи папки");
      if (!is.str(set.operations.file)) at(`${path}.operations.file`, "ожидается имя файла");
      for (const key of ["ownerArg", "opArg"]) if (!Number.isInteger(set.operations[key]) || set.operations[key] < 0) at(`${path}.operations.${key}`, "ожидается номер аргумента");
    }
    if (typeof set.sliceCycles !== "boolean") at(`${path}.sliceCycles`, "true — срезы не образуют цикла по публичным входам, false — не проверяется");
    if (!is.str(set.contractAlias)) at(`${path}.contractAlias`, "ожидается псевдоним"); template(set.coreDir, `${path}.coreDir`);
    if (object(set.foreignSlice, `${path}.foreignSlice`, ["entry", "contract"])) { template(set.foreignSlice.entry, `${path}.foreignSlice.entry`); template(set.foreignSlice.contract, `${path}.foreignSlice.contract`); }
  }
  for (const [name, set] of Object.entries(raw.ownership ?? {})) {
    const path = `$.ownership.${name}`;
    if (!object(set, path, ["writers", "dataBinders", "privateBinders", "methodOrUfcsBinders", "pathWriters", "rawStoreType", "rawStoreConstructors", "rawStoreCustomConstructor", "stateDir", "reservedTopDirs", "platformStateStems", "keyMustEqual", "reads"])) continue;
    strings(set.writers, `${path}.writers`);
    for (const key of ["dataBinders", "privateBinders", "pathWriters", "rawStoreConstructors", "reservedTopDirs", "platformStateStems"]) {
      if (set[key] !== undefined) strings(set[key], `${path}.${key}`, { empty: true });
    }
    for (const key of ["dataBinders", "privateBinders"]) {
      for (const item of Array.isArray(set[key]) ? set[key] : []) {
        if (Array.isArray(set.writers) && !set.writers.includes(item)) at(`${path}.${key}`, `«${item}» не входит в writers`);
      }
    }
    if (set.methodOrUfcsBinders !== undefined && object(set.methodOrUfcsBinders, `${path}.methodOrUfcsBinders`)) {
      for (const [k, v] of Object.entries(set.methodOrUfcsBinders)) {
        if (Array.isArray(set.writers) && !set.writers.includes(k)) at(`${path}.methodOrUfcsBinders.${k}`, `«${k}» не входит в writers`);
        if (!Number.isInteger(v) || v < 0) at(`${path}.methodOrUfcsBinders.${k}`, "ожидается неотрицательный номер аргумента");
      }
    }
    for (const key of ["rawStoreType", "rawStoreCustomConstructor", "stateDir"]) {
      if (set[key] !== undefined && !is.str(set[key])) at(`${path}.${key}`, "ожидается непустая строка");
    }
    if (set.keyMustEqual !== "slice-id") at(`${path}.keyMustEqual`, "поддерживается «slice-id»");
    if (set.reads !== "free") at(`${path}.reads`, "поддерживается «free»");
  }
  if (object(raw.layout, "$.layout", ["sharedProjects"]) && !is.str(raw.layout.sharedProjects)) at("$.layout.sharedProjects", "ожидается имя папки");
  validateHistory(raw.history, at, { object, strings, regex, root: raw.root });
  if (object(raw.release, "$.release", ["omit", "empty"])) {
    strings(raw.release.omit, "$.release.omit", { empty: true });
    if (object(raw.release.empty, "$.release.empty")) for (const [file, content] of Object.entries(raw.release.empty)) if (!is.obj(content)) at(`$.release.empty.${file}`, "ожидается объект");
  }
  for (const [name, set] of Object.entries(raw.sources ?? {})) {
    const path = `$.sources.${name}`;
    if (!object(set, path, ["exclude", "templates", "dataPaths"])) continue;
    strings(set.exclude, `${path}.exclude`); strings(set.templates, `${path}.templates`, { empty: true }); strings(set.dataPaths, `${path}.dataPaths`, { empty: true });
  }
  return errors;
}

/** The history of a project (standard/history.mjs reads it): record fields and statuses, folders, artifact states, the codes of the checks. */
// A new code is a change of the check (standard/history.mjs) and of history.checks in rules.json together; this list is the check's own vocabulary.
// access.file lives in the root of the project (next to project.json); .history/ is a derived folder listed in root.*.products.
const HISTORY_CHECKS = ["bad-record", "lost-link", "duplicate-id", "foreign-result", "approved-without-history", "rejected-in-approved", "unsuperseded", "unreconciled-external", "confidential-in-shared", "lost-material", "changed-material"];
function validateHistory(h, at, { object, strings, regex, root }) {
  if (!object(h, "$.history", ["dirs", "idPattern", "decision", "run", "artifacts", "access", "checks", "accessNote", "materials"])) return;
  if (object(h.dirs, "$.history.dirs", ["decisions", "runs", "index"])) {
    for (const key of ["decisions", "runs", "index"]) if (!is.str(h.dirs[key]) || /[\\/]/.test(h.dirs[key]) || h.dirs[key].includes("..")) at(`$.history.dirs.${key}`, "ожидается имя папки в корне проекта");
  }
  regex(h.idPattern, "$.history.idPattern");
  if (is.str(h.idPattern) && !(h.idPattern.startsWith("^") && h.idPattern.endsWith("$"))) at("$.history.idPattern", "шаблон ID обязан быть привязан: ^…$ (иначе «a/../b» пройдёт)");
  for (const key of ["decisions", "runs"]) {
    for (const [name, set] of Object.entries(root ?? {})) if (is.str(h.dirs?.[key]) && !(set?.dirs ?? []).includes(h.dirs[key])) at(`$.history.dirs.${key}`, `папки «${h.dirs[key]}» нет в $.root.${name}.dirs: она должна быть допустима в корне каждого вида`);
  }
  if (is.str(h.access?.file)) {
    for (const [name, set] of Object.entries(root ?? {})) if (!(set?.files ?? []).includes(h.access.file)) at("$.history.access.file", `файла «${h.access.file}» нет в $.root.${name}.files: он должен быть допустим в корне каждого вида`);
  }
  for (const [part, spec] of [["decision", h.decision], ["run", h.run]]) {
    const known = [...(spec?.required ?? []), ...(spec?.optional ?? [])];
    for (const field of spec?.lists ?? []) if (!known.includes(field)) at(`$.history.${part}.lists`, `поле «${field}» не объявлено ни в required, ни в optional`);
  }
  if (object(h.decision, "$.history.decision", ["required", "optional", "lists", "statuses"])) {
    strings(h.decision.required, "$.history.decision.required"); strings(h.decision.optional, "$.history.decision.optional", { empty: true });
    strings(h.decision.lists, "$.history.decision.lists", { empty: true }); strings(h.decision.statuses, "$.history.decision.statuses");
  }
  if (object(h.run, "$.history.run", ["required", "optional", "lists", "outcomes", "folders"])) {
    strings(h.run.required, "$.history.run.required"); strings(h.run.optional, "$.history.run.optional", { empty: true });
    strings(h.run.lists, "$.history.run.lists", { empty: true }); strings(h.run.outcomes, "$.history.run.outcomes"); strings(h.run.folders, "$.history.run.folders");
  }
  if (object(h.artifacts, "$.history.artifacts", ["file", "states"])) {
    if (!is.str(h.artifacts.file)) at("$.history.artifacts.file", "ожидается имя файла");
    strings(h.artifacts.states, "$.history.artifacts.states");
  }
  if (object(h.access, "$.history.access", ["file", "levels"])) {
    if (!is.str(h.access.file)) at("$.history.access.file", "ожидается имя файла");
    strings(h.access.levels, "$.history.access.levels");
  }
  if (!is.str(h.accessNote) || !h.accessNote) at("$.history.accessNote", "ожидается текст границы доступа для памятки");
  if (object(h.materials, "$.history.materials", ["refPattern", "versionPattern", "file"])) {
    regex(h.materials.refPattern, "$.history.materials.refPattern"); regex(h.materials.versionPattern, "$.history.materials.versionPattern");
    if (!is.str(h.materials.file) || !h.materials.file.includes("{path}") || !h.materials.file.includes("{version}")) at("$.history.materials.file", "ожидается шаблон с {path} и {version}");
  }
  strings(h.checks, "$.history.checks");
  for (const code of Array.isArray(h.checks) ? h.checks : []) if (!HISTORY_CHECKS.includes(code)) at("$.history.checks", `код «${code}» проверка не знает (известные: ${HISTORY_CHECKS.join(", ")})`);
  for (const code of HISTORY_CHECKS) if (Array.isArray(h.checks) && !h.checks.includes(code)) at("$.history.checks", `нет кода «${code}»: проверка его выдаёт`);
}

const globToRegex = (glob) => new RegExp(`^${glob.replace(/[.+^${}()|[\]\\]/g, "\\$&").replaceAll("*", "[^/]*").replaceAll("?", "[^/]")}$`);

let cached = null;
/** The parsed rules file, checked against the schema; a damaged file is an error that names the place. */
export function loadRules(file = RULES_FILE) {
  const text = readFileSync(file, "utf8");
  if (cached?.file === file && cached.text === text) return cached.rules;
  let raw;
  try { raw = JSON.parse(text); } catch (error) { throw new CanonSourceError(`${file}: не JSON (${error.message})`); }
  const errors = validateRules(raw);
  if (errors.length) throw new CanonSourceError(`${file}:\n  ${errors.join("\n  ")}`);
  cached = { file, text, rules: raw };
  return raw;
}

/** `project.json` of a root: `{ project, errors }`. */
export function readProject(root, raw = loadRules()) {
  const file = join(root, PROJECT_FILE);
  if (!existsSync(file)) {
    return { project: null, errors: [`${PROJECT_FILE}: нет файла; без него канон не знает вид проекта. Добавьте {"project_id": "p-<имя>-<6 hex>", "title": "…", "owner": "…", "kind": "${Object.keys(raw.kinds)[0]}"} (виды: ${Object.keys(raw.kinds).join(", ")})`] };
  }
  let project;
  try { project = JSON.parse(readFileSync(file, "utf8")); } catch { return { project: null, errors: [`${PROJECT_FILE}: не JSON`] }; }
  const errors = [];
  if (!is.obj(project)) return { project: null, errors: [`${PROJECT_FILE}: ожидается объект`] };
  if (typeof project.project_id !== "string" || !PROJECT_ID.test(project.project_id)) errors.push(`${PROJECT_FILE}: project_id вида p-<имя>-<6 hex>, получено ${JSON.stringify(project.project_id)}`);
  if (!is.str(project.title)) errors.push(`${PROJECT_FILE}: нет title`);
  if (!is.str(project.owner)) errors.push(`${PROJECT_FILE}: нет owner`);
  if (!is.str(project.kind)) errors.push(`${PROJECT_FILE}: нет kind (виды: ${Object.keys(raw.kinds).join(", ")})`);
  else if (!(project.kind in raw.kinds)) errors.push(`${PROJECT_FILE}: неизвестный kind «${project.kind}» (виды: ${Object.keys(raw.kinds).join(", ")})`);
  if (project.canon !== undefined) errors.push(...pinErrors(project.canon));
  errors.push(...targetErrors(project, raw.kinds[project.kind]));
  return { project: errors.length ? null : project, errors };
}

/** The targets of a project (`targets` in project.json): required for a kind that has targets, and only the kind's own. */
function targetErrors(project, spec) {
  if (!spec) return [];
  const own = spec.targets;
  if (!own.length) return project.targets === undefined || (Array.isArray(project.targets) && !project.targets.length) ? [] : [`${PROJECT_FILE}: вид ${project.kind} целей не имеет, targets пуст или не нужен`];
  if (!Array.isArray(project.targets)) return [`${PROJECT_FILE}: нет targets (цели вида ${project.kind}: ${own.join(", ")}); ветви неназванных целей канон не допускает`];
  const errors = [];
  if (!project.targets.length) errors.push(`${PROJECT_FILE}: targets пуст: нужна хотя бы одна цель (${own.join(", ")})`);
  project.targets.forEach((target, i) => {
    if (!own.includes(target)) errors.push(`${PROJECT_FILE}: цель «${target}» не входит в вид ${project.kind} (допустимы: ${own.join(", ")})`);
    else if (project.targets.indexOf(target) !== i) errors.push(`${PROJECT_FILE}: цель «${target}» повторена`);
  });
  return errors;
}

/** The pin of a project to a release of the canon: `canon: { version, release_id }`. A project declares nothing else about itself: which project is the source of the canon is a record of the system (canon/sources.json). */
function pinErrors(pin) {
  if (!is.obj(pin)) return [`${PROJECT_FILE}: canon — ожидается объект {version, release_id}`];
  const errors = Object.keys(pin).filter((key) => !["version", "release_id"].includes(key)).map((key) => `${PROJECT_FILE}: canon.${key}: неизвестный ключ`);
  if (!is.str(pin.version)) errors.push(`${PROJECT_FILE}: canon.version — нужна строка`);
  if (typeof pin.release_id !== "string" || !/^[0-9A-Za-z.]+-[0-9a-f]{12}$/.test(pin.release_id)) errors.push(`${PROJECT_FILE}: canon.release_id вида <версия>-<12 hex>`);
  return errors;
}

/** The rules of the project at `root`, in the shape the checks use. Throws CanonSourceError when the project has no valid kind. */
export function rulesFor(root, { rules: override } = {}) {
  const raw = override ?? loadRules();
  const { project, errors } = readProject(root, raw);
  if (!project) throw new CanonSourceError(errors.join("\n"));
  return deriveRules(raw, project.kind, project);
}

/** Where the slices live and what their public IDs look like: the same for every kind (src/slices/<id>). */
export function sliceLayout(raw = loadRules()) {
  const { root, id } = raw.slices;
  const slug = id.slug;
  const scopes = id.scopes.map((scope) => scope.replaceAll("<slug>", slug)).join("|");
  return {
    root, slug, scopes, maxSegment: id.maxSegment,
    common: id.scopes[0], directions: id.scopes[1].split("/")[0],
    format: new RegExp(`^(?:${scopes})\\/${slug}$`),
    pathPattern: new RegExp(`^${root}/((?:${scopes})/${slug})(?:/(.*))?$`),
  };
}

/** The rules of one kind, without a project (the generator of new projects and the memo). */
export function deriveRules(raw, kind, project = null) {
  const spec = raw.kinds[kind];
  const root = raw.root[spec.root];
  const tree = raw.nodes[spec.tree];
  const deps = raw.dependencies[spec.dependencies];
  const services = [...deps.platformModulesForSlices, ...Object.keys(deps.platformModulesRestricted), ...deps.platformInternal];
  const own = raw.ownership[spec.ownership];
  const sources = raw.sources[spec.sources];
  const slice = tree.slice;
  const layout = sliceLayout(raw);
  const { root: sliceRoot, slug, scopes } = layout;
  const required = [];
  for (const [node, nodeSpec] of Object.entries(slice.nodes)) {
    if (nodeSpec.required) required.push([node, nodeSpec.required]);
    for (const [file, why] of Object.entries(nodeSpec.requiredFiles ?? {})) required.push([`${node}/${file}`, why]);
  }
  const mentionPatterns = root.deprecated.mentions.map((mention) => mention.replaceAll("<name>", "[a-z0-9-]+").replace(/[.+^${}()|[\]\\]/g, (ch) => ch).replaceAll("/", "\\/"));
  const entryStem = deps.foreignSlice.entry;
  const entryDir = dirname(entryStem);
  return {
    kind, project, raw, projectTargets: project?.targets ?? null, branches: spec.branches ?? null, notChecked: spec.notChecked, targets: spec.targets, generate: spec.generate, title: spec.title,
    root: { files: new Set(root.files), dirs: new Set(root.dirs), documents: root.documents, products: new Set(root.products) },
    deprecated: {
      mentions: root.deprecated.mentions.length ? new RegExp(`(?:^|[^\\w./-])(${mentionPatterns.map((m) => (m.endsWith("\\/") ? m : `${m}\\b`)).join("|")})`) : null,
      moved: root.deprecated.moved,
    },
    srcTree: tree.tree, places: tree.places, memo: tree.memo, scanned: tree.scanned, bannedNames: new Set(tree.bannedNames),
    appRuleFiles: new RegExp(tree.server.forbiddenRuleFiles),
    platformServiceFiles: services.length ? new RegExp(`^src\\/app\\/server\\/src\\/(?:${services.join("|")})(?:\\.rs|\\/)`) : /^(?!)/,
    decisionFiles: new RegExp(`(?:${tree.decisions.extensions.map((e) => e.replace(".", "\\.")).join("|")})$`, "i"),
    decisionsRole: tree.decisions.role,
    slice: {
      root: sliceRoot, nodes: slice.nodes, nodeNames: new Set(Object.keys(slice.nodes)),
      uiTargets: new Set(slice.nodes.ui?.targets ?? []), required, bannedNames: new Set(slice.bannedNames),
      slug, scopes, idPattern: new RegExp(`^(?:${scopes})\\/(${slug})$`), format: layout.format, maxSegment: layout.maxSegment,
      viewModule: slice.viewModule, logicRootFiles: new Set(slice.logicRootFiles), template: slice.template, templateDir: slice.templateDir, testFile: new RegExp(slice.testFiles),
      common: layout.common, directions: layout.directions, crossScope: raw.slices.crossScope,
      pathPattern: layout.pathPattern, screen: slice.screen,
    },
    deps: {
      platformInternal: new Set(deps.platformInternal),
      publicImports: new Set(deps.publicImports), contractAlias: deps.contractAlias, platformModules: new Set(deps.platformModulesForSlices), platformModulesRestricted: new Map(Object.entries(deps.platformModulesRestricted).map(([module, ids]) => [module, new Set(ids)])),
      coreDir: deps.coreDir, containers: deps.containers, engineCore: deps.engineCore ?? null, sliceCycles: deps.sliceCycles, operations: deps.operations ?? null, entryDir, entryPattern: new RegExp(`^${entryStem.replaceAll("/", "\\/")}(?:\\.[cm]?[tj]sx?)?$`),
      entryFolder: entryDir, contractDir: deps.foreignSlice.contract,
    },
    ownership: {
      writers: new Set(own.writers),
      dataBinders: new Set(own.dataBinders ?? []),
      privateBinders: new Set(own.privateBinders ?? []),
      ufcsOwnerArg: new Map(Object.entries(own.methodOrUfcsBinders ?? {})),
      pathWriters: new Set(own.pathWriters ?? []),
      rawStoreType: own.rawStoreType ?? null,
      rawStoreConstructors: new Set(own.rawStoreConstructors ?? []),
      rawStoreCustomConstructor: own.rawStoreCustomConstructor ?? null,
      stateDir: own.stateDir ?? "state",
      reservedTopDirs: new Set(own.reservedTopDirs ?? []),
      platformStateStems: new Set(own.platformStateStems ?? []),
    },
    sources: {
      exclude: sources.exclude.map(globToRegex), excludeGlobs: sources.exclude, templates: new Set(sources.templates), dataPaths: sources.dataPaths,
    },
  };
}
