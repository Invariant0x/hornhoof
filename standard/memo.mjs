import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CanonSourceError, rulesFor } from "./canon/rules.mjs";

// The memo (памятка) of the canon: the part of AGENTS.md, ARCHITECTURE.md and standard/README.md between the marks
// below is generated from standard/canon/rules.json. The `canon` check regenerates it and compares byte by byte;
// `node standard/memo.mjs --write` rewrites it. Text outside the marks is the author's own.
export const BEGIN = "<!-- canon:begin -->";
export const END = "<!-- canon:end -->";

const list = (items) => items.map((item) => `\`${item}\``).join(", ");
const table = (head, rows) => [`| ${head.join(" | ")} |`, `| ${head.map(() => "---").join(" | ")} |`, ...rows.map((row) => `| ${row.join(" | ")} |`)].join("\n");
const SOURCE = "Раздел создаётся из `standard/canon/rules.json`. После изменения правил запустите `node standard/memo.mjs --write`.";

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
    out.push("### Адрес среза и зависимости", "",
      `Публичный ID повторяет путь внутри каталога \`${root}/\`. Общий сценарий хранится в \`${root}/${common}/<имя>\`, сценарий направления в \`${root}/${directions}/<направление>/<имя>\`. Поле \`id\` идёт первым в \`feature.json\`.`, "",
      "В направлении может быть сколько угодно самостоятельных срезов. Имя можно повторить в другом направлении. Вложенных срезов и пустых направлений нет. Другой облик одного экрана храните в `ui/web/looks/<облик>`, другое поведение выделяйте в самостоятельный срез.",
      "Общие сценарии не обращаются к направлениям. Одно направление не зависит от другого. Внутри своей области и из направления в общую часть допустимы только публичный вход, контракты и объявленные операции владельца.", "");
    if (screen) out.push(`У среза с экраном укажите \`"${screen.flag}": true\` и реализуйте \`${screen.file}\`. Серверному сценарию достаточно паспорта, API и тестов. Создайте его командой \`npm run feature -- add ${common}/report --no-screen\` или с \`"${screen.flag}": false\` в плане.`, "");
  }
  if (section === "places") {
    out.push("### Работа через Git", "", ...rules.raw.git.map((rule, i) => `${i + 1}. ${rule}`), "");
    out.push("### Перед сдачей", "",
      "Проверьте ссылки на материалы в чистой копии. Утверждённый выпуск сверяет система вне редактируемого проекта. Изменение номера или файлов стандарта без принятого выпуска блокирует сдачу.",
      ...(Object.values(rules.memo).includes("boundaries") ? [
        "Сначала сверяйтесь с ARCHITECTURE.md. Технический механизм для нескольких срезов принадлежит платформе. Запросите у хоста доступ к данным среза. Для каждого ограничения проверьте отказ на примере нарушения и успех на корректном варианте.",
      ] : []), "");
    out.push("### Куда класть файл", "", table(["Назначение", "Единственный адрес"], places(rules)), "",
      `В корне допустимы только ${list([...rules.root.files])} и папки ${list([...rules.root.dirs])}. Неиспользуемого нет: пустых папок и пустых файлов не бывает.`, "",
      `Доступ к истории: ${rules.raw.history.accessNote}.`);
  } else if (section === "boundaries") {
    const { deps } = rules;
    out.push("### Общий технический код", "",
      "Механизм для нескольких сценариев принадлежит техническому модулю в src/platform. Публичный вход объявляют в правилах доступа. Условия предметной области остаются у владельца сценария.",
      "Повтор исполняемого кода между разными срезами или между срезом и платформой блокирует сдачу. Проверка ищет совпадения от " +
        thresholds.duplicateMinTokens + " токенов на " + thresholds.duplicateMinLines + " строках. При проверке изменений учитывается наличие обеих копий в базе.",
      "Порог длины файла составляет " + thresholds.fileLines + " строк, тестового файла — " + thresholds.testFileLines +
        ". Для функции это " + thresholds.functionLines + " строк, для тестовой функции — " + thresholds.testFunctionLines +
        ". Пороги сложности и вложенности составляют " + thresholds.functionComplexity + " и " + thresholds.functionNesting +
        ". Превышения требуют разбора на ревью и выводятся как предупреждения.", "");
    out.push("### Доступ к ресурсам", "",
      "Хост выдаёт срезу его собственные ресурсы. Подключение базы, доступ к файлам и переменным окружения выполняет платформа. Не передавайте срезу необработанное соединение, путь ко всему хранилищу или весь набор настроек. В рабочий код запрещено включать тестовые реализации.",
      "Перед сдачей проверьте правильный доступ и отказ для чужого среза. Сверьте исходники с выпуском внешней командой canon-check. Материалы для запуска и инструкции должны открываться из чистой копии Git.", "");
    out.push("### Границы срезов", "",
      ...(deps.platformInternal.size ? ["- Только платформе и приложению доступны " + list([...deps.platformInternal]) + "."] : []),
      `- Срез обращается к чужому срезу только через ${list([`${deps.entryDir}/index`])} и \`${deps.contractDir}/\` (типы — через \`export type\`).`,
      `- Общие псевдонимы клиента: ${deps.publicImports.size ? `${list([...deps.publicImports])} и ` : ""}${list([deps.contractAlias])}; прочие запрещены.`,
      ...(deps.platformInternal.size ? [`- Платформу сервера срез берёт по пути крейта: любой модуль, кроме внутренних${[...deps.platformModulesRestricted].map(([module, ids]) => ` и \`${module}\` (открыт только срезу ${list([...ids])})`).join("")}; приложение (\`crate::\`) недоступно срезу.`] : []),
      ...(deps.engineCore ? [`- Ядро движка (\`${deps.engineCore.dir}/\`) экспортирует ровно то, что перечислено в \`${deps.engineCore.contract}\`; контракт не называет типов срезов, ядро не импортирует срезы и приложение. ${deps.engineCore.boundary}`] : []),
      ...(deps.operations ? ["- В `contract/operations.json` у каждой операции непустой список `callers` с полными ID. Для служебного вызова укажите `serviceActors`. Сервер проверяет выдачу вызывающего среза и полномочия пользователя при каждом обращении. Ответ `returns` со значением `dir` доступен только через `operations::open`."] : []),
      ...(deps.sliceCycles ? ["- Срезы не образуют цикла: ребро — импорт публичного входа чужого среза или вызов его операции (`operations::call`, операция объявлена в `contract/operations.json` владельца). Импорты только `contract/` и чтения чужих записей (`read_records`) рёбрами не считаются: цикл через чтение записей канон не видит."] : []),
      `- Данные пишет только владелец: ${list([...rules.ownership.writers])} принимают ключ, равный публичному ID среза-автора${rules.ownership.pathWriters.size ? `; файловые записи (${list([...rules.ownership.pathWriters])}) идут только через привязанный к владельцу \`SliceStore\` (канонические пути выводятся из ID среза, служебные файлы платформы запрещены)` : ""}.`,
      "Полный ID обязателен в именах операций, командах сборки и публичных ссылках на срез.");
  } else if (section === "map") {
    const tree = rules.srcTree;
    out.push("### Карта дерева", "",
      `Корень проекта вида \`${rules.kind}\`: ${list([...rules.root.files])}; папки ${list([...rules.root.dirs])}. Продукты сборки (${list([...rules.root.products])}) в дерево не входят.`, "",
      table(["Папка", "Допустимо внутри"], Object.entries(tree).map(([parent, names]) => [`\`src${parent ? `/${parent}` : ""}\``, list(names)])), "",
      "### Узлы среза", "",
      table(["Узел", "Адрес", "Роль", "Обязательность"], Object.entries(rules.slice.nodes).map(([name, node]) => {
        const need = [...(node.required ? [node.required] : []), ...Object.entries(node.requiredFiles ?? {}).map(([f, why]) => `${f} (${why})`)];
        return [`\`${name}\``, `\`${node.place}\``, node.role, need.join("; ") || "по необходимости"];
      })), "",
      `Свалки запрещены: ${list([...rules.bannedNames])} в дереве и ${list([...rules.slice.bannedNames])} внутри среза. В \`decisions/\`: ${rules.decisionsRole}.`, "",
      `Секреты, ключи, базы и данные установки в исходники не входят: ${list(rules.sources.excludeGlobs)}; шаблон переменных (${list([...rules.sources.templates])}) допустим только без значений.`, "",
      `Доступ к истории: ${rules.raw.history.accessNote}.`);
  } else {
    throw new Error(`Памятка не предусмотрена для ${file}`);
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
    if (!existsSync(full)) { errors.push(`${file}: нет файла (в нём живёт памятка канона)`); continue; }
    const parts = split(readFileSync(full, "utf8"));
    if (!parts) { errors.push(`${file}: нет меток ${BEGIN} … ${END} (ровно одна пара) для памятки канона`); continue; }
    if (parts.inside !== `\n${renderMemo(file, rules)}`) errors.push(`${file}: памятка расходится с standard/canon/rules.json (пересоберите: node standard/memo.mjs --write)`);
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
    if (!parts) throw new Error(`${file}: нет меток ${BEGIN} … ${END}`);
    const next = `${parts.before}\n${renderMemo(file, rules)}${parts.after}`;
    if (next !== `${parts.before}${parts.inside}${parts.after}`) { writeFileSync(full, next); changed.push(file); }
  }
  return changed;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  if (process.argv[2] === "--write") {
    const changed = writeMemo({ root: process.argv[3] ?? "." });
    console.log(changed.length ? `Памятка обновлена: ${changed.join(", ")}` : "Памятка уже актуальна");
  } else {
    const errors = memoErrors({ root: process.argv[2] ?? "." });
    if (errors.length) { console.error(errors.join("\n")); process.exitCode = 1; } else console.log("Памятка: OK");
  }
}
