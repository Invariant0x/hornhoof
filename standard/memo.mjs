import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CanonSourceError, rulesFor } from "./canon/rules.mjs";

// The memo of the canon: the part of AGENTS.md, ARCHITECTURE.md and standard/README.md between the marks
// below is generated from standard/canon/rules.json. The `canon` check regenerates it and compares byte by byte;
// `node standard/memo.mjs --write` rewrites it. Text outside the marks is the author's own.
export const BEGIN = "<!-- canon:begin -->";
export const END = "<!-- canon:end -->";

const list = (items) => items.map((item) => `\`${item}\``).join(", ");
const table = (head, rows) => [`| ${head.join(" | ")} |`, `| ${head.map(() => "---").join(" | ")} |`, ...rows.map((row) => `| ${row.join(" | ")} |`)].join("\n");
const SOURCE = "This section is generated from `standard/canon/rules.json`. After changing the rules run `node standard/memo.mjs --write`.";

function places(rules) {
  const rows = Object.values(rules.places).map((place) => [place.role, place.place]);
  for (const node of Object.values(rules.slice.nodes)) rows.push([node.role, node.place]);
  return rows;
}

/** The generated text for one memo file (the lines between the marks, newline at the end). */
export function renderMemo(file, rules) {
  const section = rules.memo[file];
  const out = [SOURCE, ""];
  const { thresholds } = rules.raw.quality;
  if (Object.keys(rules.slice.nodes).length) {
    const { root, common, directions, screen } = rules.slice;
    out.push("### Slice address and dependencies", "",
      `The public ID repeats the path inside \`${root}/\`. A shared scenario lives in \`${root}/${common}/<name>\`, a direction scenario in \`${root}/${directions}/<direction>/<name>\`. The \`id\` field comes first in \`feature.json\`.`, "",
      `A direction holds any number of independent slices. A name may repeat in another direction. No nested slices, no empty directions.${rules.open ? "" : " Keep another look of the same screen in `ui/web/looks/<look>`, make other behaviour its own slice."}`,
      rules.open
        ? "Shared scenarios do not reach into directions. One direction does not depend on another. Within your own area, and from a direction into the shared part, only a slice's contracts are allowed."
        : "Shared scenarios do not reach into directions. One direction does not depend on another. Within your own area, and from a direction into the shared part, only the public entry, contracts and the owner's declared operations are allowed.", "");
    if (screen) out.push(`For a slice with a screen set \`"${screen.flag}": true\` and implement \`${screen.file}\`. A server scenario needs only a passport, an API and tests. Create it with \`npm run feature -- add ${common}/report --no-screen\` or with \`"${screen.flag}": false\` in the plan.`, "");
  }
  if (section === "places") {
    out.push("### Working through Git", "", ...rules.raw.git.map((rule, i) => `${i + 1}. ${rule}`), "");
    out.push("### Before handing in", "",
      "Check links to materials in a clean copy. The approved release is compared by the system outside the project being edited. Changing the standard's version or files without an accepted release blocks handing in.",
      ...(Object.values(rules.memo).includes("boundaries") ? [
        "Consult ARCHITECTURE.md first. A technical mechanism for several slices belongs to the platform. Ask the host for access to the slice's data. For every restriction, check refusal on a violating example and success on a correct one.",
      ] : []), "");
    out.push("### Where to put a file", "", table(["Purpose", "The only address"], places(rules)), "",
      rules.open
        ? `The root holds the folders ${list([...rules.root.dirs])} and the files the project and its technology need. What git ignores is not part of the tree; a technology that wants a folder of its own is pointed into \`stack/\` by its setting. Nothing unused: no empty folders, no empty files.`
        : `The root allows only ${list([...rules.root.files])} and the folders ${list([...rules.root.dirs])}. Nothing unused: no empty folders, no empty files.`, "",
      `History access: ${rules.raw.history.accessNote}.`);
  } else if (section === "boundaries" && rules.open) {
    out.push("### Slice boundaries", "",
      "- A slice reaches another slice only through its `contract/` (a web client's public entry `ui/web/index` too), in any language: a path into its other folders is refused. Wiring the parts together belongs to `src/app/`.",
      "- In TypeScript, JavaScript and Rust the check also reads imports, cycles between slices and raw access to files, databases and environment variables; in every language it looks only at paths.",
      "- A mechanism for several scenarios belongs to `src/platform`; domain rules stay with the scenario's owner. Only the owner changes its data.");
  } else if (section === "boundaries") {
    const { deps } = rules;
    out.push("### Shared technical code", "",
      "A mechanism for several scenarios belongs to a technical module in src/platform. Its public entry is declared in the access rules. Domain conditions stay with the scenario's owner.",
      "Repeated executable code between slices, or between a slice and the platform, blocks handing in. The check looks for matches of at least " +
        thresholds.duplicateMinTokens + " tokens over " + thresholds.duplicateMinLines + " lines. When checking changes, the presence of both copies in the base is taken into account.",
      "The file length limit is " + thresholds.fileLines + " lines, for a test file " + thresholds.testFileLines +
        ". For a function it is " + thresholds.functionLines + " lines, for a test function " + thresholds.testFunctionLines +
        ". The complexity and nesting limits are " + thresholds.functionComplexity + " and " + thresholds.functionNesting +
        ". Exceeding them requires a look in review and is printed as a warning.", "");
    out.push("### Resource access", "",
      "The host hands a slice its own resources. The platform connects the database and accesses files and environment variables. Do not give a slice a raw connection, the path to the whole storage or the full set of settings. Test implementations are forbidden in production code.",
      "Before handing in, check correct access and refusal for another slice. Compare the sources with the release using the external canon-check command. Launch materials and instructions must open from a clean Git copy.", "");
    out.push("### Slice boundaries", "",
      ...(deps.platformInternal.size ? ["- Available only to the platform and the application: " + list([...deps.platformInternal]) + "."] : []),
      `- A slice reaches another slice only through ${list([`${deps.entryDir}/index`])} and \`${deps.contractDir}/\` (types through \`export type\`).`,
      `- Common client aliases: ${deps.publicImports.size ? `${list([...deps.publicImports])} and ` : ""}${list([deps.contractAlias])}; others are forbidden.`,
      ...(deps.platformInternal.size ? [`- A slice takes the server platform by crate path: any module except the internal ones${[...deps.platformModulesRestricted].map(([module, ids]) => ` and \`${module}\` (open only to slice ${list([...ids])})`).join("")}; the application (\`crate::\`) is not available to a slice.`] : []),
      ...(deps.operations ? ["- In `contract/operations.json` every operation has a non-empty `callers` list of full IDs. For a service call give `serviceActors`. The server checks the calling slice's grant and the user's rights on every call. A `returns` answer of `dir` is available only through `operations::open`."] : []),
      ...(deps.sliceCycles ? ["- Slices form no cycle: an edge is an import of another slice's public entry or a call of its operation (`operations::call`, declared in the owner's `contract/operations.json`). Imports of `contract/` only and reads of others' records (`read_records`) are not edges: the canon does not see a cycle through record reads."] : []),
      `- Only the owner writes data: ${list([...rules.ownership.writers])} take a key equal to the public ID of the authoring slice${rules.ownership.pathWriters.size ? `; file writes (${list([...rules.ownership.pathWriters])}) go only through a \`SliceStore\` bound to the owner (canonical paths are derived from the slice ID, platform service files are forbidden)` : ""}.`,
      "The full ID is mandatory in operation names, build commands and public references to a slice.");
  } else if (section === "map") {
    const tree = rules.srcTree;
    out.push("### Tree map", "",
      `Root of a \`${rules.kind}\` project: ${list([...rules.root.files])}; folders ${list([...rules.root.dirs])}. Build products (${list([...rules.root.products])}) are not part of the tree.`, "",
      table(["Folder", "Allowed inside"], Object.entries(tree).map(([parent, names]) => [`\`src${parent ? `/${parent}` : ""}\``, list(names)])), "",
      "### Slice nodes", "",
      table(["Node", "Address", "Role", "Required"], Object.entries(rules.slice.nodes).map(([name, node]) => {
        const need = [...(node.required ? [node.required] : []), ...Object.entries(node.requiredFiles ?? {}).map(([f, why]) => `${f} (${why})`)];
        return [`\`${name}\``, `\`${node.place}\``, node.role, need.join("; ") || "as needed"];
      })), "",
      `Dumping grounds are forbidden: ${list([...rules.bannedNames])} in the tree and ${list([...rules.slice.bannedNames])} inside a slice. In \`decisions/\`: ${rules.decisionsRole}.`, "",
      `Secrets, keys, databases and installation data stay out of the sources: ${list(rules.sources.excludeGlobs)}; a variable template (${list([...rules.sources.templates])}) is allowed only without values.`, "",
      `History access: ${rules.raw.history.accessNote}.`);
  } else {
    throw new Error(`No memo is defined for ${file}`);
  }
  return out.join("\n") + "\n";
}

function split(text) {
  const begin = text.indexOf(BEGIN);
  const end = text.indexOf(END);
  if (begin < 0 || end < 0 || text.indexOf(BEGIN, begin + 1) >= 0 || text.indexOf(END, end + 1) >= 0 || end < begin) return null;
  return { before: text.slice(0, begin + BEGIN.length), inside: text.slice(begin + BEGIN.length, end), after: text.slice(end) };
}

/** Errors of the memo files of a project: no marks, or a text that differs from the generated one. */
export function memoErrors({ root = ".", rules: override } = {}) {
  let rules;
  try { rules = rulesFor(root, { rules: override }); } catch (error) { if (error instanceof CanonSourceError) return []; throw error; }
  const errors = [];
  for (const file of Object.keys(rules.memo)) {
    const full = join(root, file);
    if (!existsSync(full)) { errors.push(`${file}: file missing (the canon memo lives in it)`); continue; }
    const parts = split(readFileSync(full, "utf8"));
    if (!parts) { errors.push(`${file}: no ${BEGIN} … ${END} marks (exactly one pair) for the canon memo`); continue; }
    if (parts.inside !== `\n${renderMemo(file, rules)}`) errors.push(`${file}: the memo differs from standard/canon/rules.json (regenerate: node standard/memo.mjs --write)`);
  }
  return errors;
}

/** Rewrites the text between the marks of every memo file; returns the files that changed. */
export function writeMemo({ root = ".", rules: override } = {}) {
  const rules = rulesFor(root, { rules: override });
  const changed = [];
  for (const file of Object.keys(rules.memo)) {
    const full = join(root, file);
    const parts = split(readFileSync(full, "utf8"));
    if (!parts) throw new Error(`${file}: no ${BEGIN} … ${END} marks`);
    const next = `${parts.before}\n${renderMemo(file, rules)}${parts.after}`;
    if (next !== `${parts.before}${parts.inside}${parts.after}`) { writeFileSync(full, next); changed.push(file); }
  }
  return changed;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  if (process.argv[2] === "--write") {
    const changed = writeMemo({ root: process.argv[3] ?? "." });
    console.log(changed.length ? `Memo updated: ${changed.join(", ")}` : "The memo is already up to date");
  } else {
    const errors = memoErrors({ root: process.argv[2] ?? "." });
    if (errors.length) { console.error(errors.join("\n")); process.exitCode = 1; } else console.log("Memo: OK");
  }
}
