import { expect, test } from "vitest";
import { say } from "#api";
import platform from "../../platform/core/said.json";
import type { Said } from "../../platform/web/said";
import { learnSaid } from "./said";

learnSaid();

const slices = import.meta.glob<Said>("../../slices/**/contract/said.json", { eager: true, import: "default" });
const files: [string, Said][] = [["platform/core/said.json", platform], ...Object.entries(slices)];
const keys = new Set(files.flatMap(([, words]) => Object.keys(words)));

// The server's own code: each sentence in it has an entry or a reason to have none.
const rust = import.meta.glob<string>(["../../{slices,platform}/**/*.rs", "../server/**/*.rs", "!../../**/tests/**", "!../../**/*tests.rs"], {
  eager: true,
  query: "?raw",
  import: "default",
});
/** Sentences no person reads on a screen: where they stand, and why. */
const unseen: readonly [RegExp, string][] = [
  [/^platform\/core\/src\/(\w+_words|ship_crew)\.rs|^slices\/shared\/crew\/logic\/hire\.rs|^slices\/shared\/project-tools\/logic\/instructions\.rs/, "what an agent is told"],
  [/^slices\/shared\/inbox\/logic\/api\.rs: (This letter|A restart|The board did|A block of|About your|The start|The previous turn|A word for)|^slices\/shared\/inbox\/logic\/groups\.rs: (A repository block|The address for)|^slices\/shared\/inbox\/logic\/deliver\.rs: \{\}( \(its words|: the file is gone)/, "what an agent is told"],
  [/^slices\/shared\/(assignments\/logic\/(officer_board\.rs|operations\.rs: (Another task|The board is|The result is|The ship)|turns\.rs: (Decide on|This task of|Another|You keep the|Write \{\} in|It is returned|This was added|The task|No result|Nobody (?:here|can)|It is the time|The sub-goals now|\{\} \{\}\. Their open|\{\} "\{\}", answered))|operations\/logic\/api\.rs: \{\}(:| is stopped| has been at work)|schedules\/logic\/api\.rs: The reminder|goals\/logic\/operations\.rs: There is no confirmed|task-copies\/logic\/api\.rs: Task)/, "what an agent is told"],
  [/^slices\/directions\/ship\/(shipyard|decor)\/logic\/operations\.rs/, "what an agent is told"],
  [/^platform\/server\/src\/tools\.rs|^slices\/shared\/(computer-access\/logic\/run|crew\/logic\/(decisions|member|operations)|first-officer\/logic\/boot|goals\/logic\/(operations|instructions)|plan-start\/logic\/operations|project-tools\/logic\/api|repository\/logic\/operations)\.rs/, "what a tool answers an agent"],
  [/^slices\/shared\/(phones\/logic\/people\.rs|(public-link|repository|settings|slack|telegram)\/logic\/api\.rs: (A member asked|The ship (cannot do it|could not (do it|save (it|the bot))|has no public)|The ship's (address|repository)|No (outside repository|Slack app is)|There is (no record named|no newer)|The (vault gave|bot @|Slack app is|chats are|record holds|list of versions|new version is)|(Slack|Telegram) does not|New versions|This (installation takes|version needs)|Not accepted))/, "what a tool answers an agent"],
  [/^(platform\/server\/src\/ports|slices\/shared\/terminals\/logic\/files)\.rs: (Your computer is|The file (is larger|c)|There is no file)/, "what a tool answers an agent"],
  [/^slices\/shared\/computer-access\/logic\/(api|hub)\.rs/, "what an agent is told"],
  [/^slices\/shared\/(terminals\/logic\/declare|operations\/logic\/(api|operations)|inbox\/logic\/operations)\.rs|^slices\/directions\/ship\/routines\/logic\/operations\.rs/, "what an agent is told"],
  [/^platform\/server\/src\/aicore(\/calls)?\.rs/, "what an agent is told, or the log: the page gets a code"],
  [/^slices\/directions\/ship\/routines\/logic\/(crew|hands|rearrange|scene|service|ship|state|steps)\.rs/, "what a person aboard is told"],
  [/\/logic\/lines\.rs|^slices\/shared\/machines\/logic\/\w+\.rs: The ship/, "an agent's own command line"],
  [/^platform\/(resources\/|server\/src\/(open_rule|resources\/|system\.rs|storage\/|storage\.rs: |resources\.rs|words\.rs: \{\}: на|work\/module_runner\/mod\.rs|machine_door|owner_link|sessions\/remembered|work\/module_runner\/web_client))|^server\/|^slices\/shared\/control\/logic\/api\.rs: Company clock/, "the build, the log and the terminal"],
  [/^slices\/shared\/(phones\/logic\/(adb|actions)|task-copies\/logic\/copies\w*)\.rs|^slices\/shared\/providers\/logic\/package_in\.rs: Unfinished work/, "another program's words, matched or sent to it"],
  [/^slices\/directions\/ship\/[^/]+\/logic\/(model|instructions)\.rs|^slices\/directions\/ship\/(ark\/logic\/api\.rs: (Cryo-awakened|Awakened|\{\} lost)|hulls\/logic\/api\.rs: (Pinned|Explicitly))/, "the ship's own records"],
  [/^slices\/shared\/assignments\/logic\/turns\.rs: (O |A |Repositório|Esse |[А-Я])/, "written per language where it stands"],
  [/^slices\/shared\/(task-copies\/logic\/room|task-turns\/logic\/boot)\.rs|^slices\/shared\/crew\/logic\/officer\.rs: First officer/, "a stored name"],
];

const blanks = (sentence: string) => sentence.replace(/\{[^{}]*\}/g, "{}");

test("the client is handed the sentences of the platform and of every slice", () => {
  expect(say("Repository not found", "ru")).toBe("Репозиторий не найден");
  expect(say("Mira: sign-in needed.", "pt-BR")).toBe("Mira: é preciso entrar.");
});

test("a sentence is written once, in every language", () => {
  const places = new Map<string, string[]>();
  for (const [file, words] of files)
    for (const [key, said] of Object.entries(words)) {
      places.set(key, [...(places.get(key) ?? []), file]);
      expect(said.ru && said["pt-BR"], `${file}: ${key}`).toBeTruthy();
    }
  expect([...places].filter(([, where]) => where.length > 1)).toEqual([]);
});

test("every sentence of the server can be said in the person's language", () => {
  const said = new Set([...keys].map(blanks));
  const missing: string[] = [];
  for (const [path, source] of Object.entries(rust)) {
    const file = path.replace(/^(\.\.\/)+/, "");
    for (const line of source.split(/#\[cfg\(test\)\]\s*mod \w+ \{/)[0]!.replace(/\\\n\s*/g, "").split("\n")) {
      if (/^\s*\/\/|eprintln!|println!|panic!|expect\(|assert|unreachable!/.test(line)) continue;
      for (const [, text = ""] of line.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
        const sentence = blanks(text.replace(/\\(["\\])/g, "$1"));
        // Words beginning with a capital letter or a value; a text of several lines is a prompt.
        if (!/^(?:[A-ZА-Я]|\{\}:? )[^\n]* [a-zа-я]/.test(sentence) || text.includes("\\n") || said.has(sentence)) continue;
        if (!unseen.some(([place]) => place.test(`${file}: ${sentence}`))) missing.push(`${file}: ${sentence}`);
      }
    }
  }
  expect([...new Set(missing)].sort()).toEqual([]);
});

test("the texts for models do not grow", () => {
  const whole = import.meta.glob<string>("../../slices/shared/crew/contract/{plan-order.txt,duties,skill-catalog,profile-catalog}*", { eager: true, query: "?raw", import: "default" });
  const told = Object.values(whole);
  for (const [path, source] of Object.entries(rust)) {
    const file = path.replace(/^(\.\.\/)+/, "");
    const code = source.split(/#\[cfg\(test\)\]\s*mod \w+ \{/)[0]!.replace(/^\s*\/\/.*$/gm, "").replace(/\\\n\s*/g, "");
    for (const [, raw, text = raw!] of code.matchAll(/r#"([\s\S]*?)"#|"((?:[^"\\]|\\.)*)"/g))
      if (unseen.find(([at]) => at.test(file) || at.test(`${file}: ${text}`))?.[1] === "what an agent is told") told.push(text!);
  }
  expect(told.join(" ").split(/\\n|\s+/).filter(Boolean).length).toBeLessThanOrEqual(8837);
});
