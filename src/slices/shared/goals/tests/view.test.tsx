import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { expect, test } from "vitest";
import {
  boardInstructions,
  decodeBoard,
  emptyBoard,
  normaliseBoard,
  type Board,
  type Block,
} from "../ui/web/display";
import { boardReply } from "../ui/web/proposal";
import { summary, reading, hasActivity, type Goal } from "../ui/web/model";
import Goals from "../ui/web/view";
import Overview from "../ui/web/Overview";

const project: Goal = {
  title: "Выпустить сайт",
  members: [
    { id: "a", name: "Ира", kind: "human" },
    { id: "b", name: "Луч", kind: "agent" },
  ],
  tasks: [
    { id: "one", title: "Макет", detail: "", ownerIds: ["a"], status: "done" },
    { id: "two", title: "Вёрстка", detail: "", ownerIds: ["a", "b"], status: "active" },
    {
      id: "three",
      title: "Контент",
      detail: "",
      ownerIds: ["b"],
      status: "active",
      output: { agentId: "b", at: 1_800_000_000_000, text: "<script>draft</script>" },
    },
    {
      id: "four",
      title: "Печать",
      detail: "",
      ownerIds: ["b"],
      status: "blocked",
      reason: "Нет доступа",
    },
  ],
};
const tasks: Block = { id: "steps", kind: "progress", source: "tasks", title: "Принятые поручения" };
const board: Board = {
  v: 2,
  label: "Запуск",
  glyph: "flag",
  primary: "steps",
  blocks: [
    tasks,
    { id: "issues", kind: "list", source: "blocked", title: "Нужна помощь" },
    { id: "drafts", kind: "list", source: "results", title: "На проверку" },
  ],
};

const decode = (spec: unknown) =>
  decodeBoard({ action: "board", answer: "Review these blocks.", board: spec });

test("counts completed work, concurrent owners, output and the actual blocking reason", () => {
  const data = summary(project);
  expect(data.groups.active).toHaveLength(2);
  expect(data.owners.get("a")).toHaveLength(2);
  expect(data.owners.get("b")).toHaveLength(3);
  expect(data.groups.blocked[0]?.reason).toBe("Нет доступа");
  expect(data.results).toHaveLength(1);
  expect(reading(tasks, data)).toEqual({ value: 1, target: 4 });
  expect(reading(tasks, summary({ ...project, tasks: [] }))).toBeUndefined();
  // The done tasks that have left the board are still counted.
  const older = summary({ ...project, past: { "": 2, launch: 5 } });
  expect(reading(tasks, older)).toEqual({ value: 8, target: 11 });
  expect(reading({ ...tasks, kind: "metric", source: "done" }, older)).toEqual({ value: 8 });
});

test("a handed-off task is unfinished, shown under its own label and is not evidence of started work", () => {
  const handed = {
    id: "h",
    title: "Печать",
    detail: "",
    ownerIds: [],
    status: "handed-off" as const,
    handoff: { from: "b", to: "a", at: 1, letter: "handoff:b:h" },
  };
  const onlyHanded = { ...project, tasks: [handed] };
  expect(summary(onlyHanded).groups["handed-off"]).toHaveLength(1);
  expect(hasActivity(onlyHanded)).toBe(false);
  const data = summary({ ...project, tasks: [...project.tasks, handed] });
  expect(reading(tasks, data)).toEqual({ value: 1, target: 5 });
});

test("cancelled work neither opens the overview nor skews active and done work", () => {
  const cancelled = {
    id: "void",
    title: "Отмена",
    detail: "",
    ownerIds: ["a"],
    status: "cancelled" as const,
    output: { agentId: "a", at: 1_800_000_000_000, text: "старый черновик" },
  };
  const lone: Goal = { title: "Выпустить сайт", tasks: [cancelled] };
  expect(hasActivity(lone)).toBe(false);
  expect(renderToStaticMarkup(<Overview goal={lone} board={board} />)).toBe("");
  const mixed: Goal = { ...project, tasks: [project.tasks[0]!, project.tasks[1]!, cancelled] };
  const data = summary(mixed);
  expect(hasActivity(mixed)).toBe(true);
  expect(data.tasks).toHaveLength(2);
  expect(Object.values(data.groups).flat()).toHaveLength(2);
  expect(data.results).toHaveLength(0);
  expect(data.owners.get("a")).toHaveLength(2);
  expect(reading(tasks, data)).toEqual({ value: 1, target: 2 });
  expect(renderToStaticMarkup(<Overview goal={mixed} board={board} />)).not.toContain("старый черновик");
});

test("a goal without a task target has no implied completion ratio", () => {
  const simple: Board = {
    ...board,
    primary: "active",
    blocks: [{ id: "active", kind: "metric", source: "active", title: "Текущие задачи" }],
  };
  const html = renderToStaticMarkup(<Goals goal={project} board={simple} />);
  expect(html).toContain("Текущие задачи");
  expect(html).not.toContain("%");
  expect(html).not.toContain("1 / 4");
});

test("only an approved live schema displays work; pending-only and legacy layouts stay empty", () => {
  const idle = { ...project, tasks: [{ ...project.tasks[0]!, status: "pending" as const }] };
  const v1 = normaliseBoard({ v: 1, label: "Old", glyph: "target", blocks: ["done"] });
  expect(v1).toEqual(emptyBoard());
  expect(hasActivity(idle)).toBe(false);
  expect(hasActivity(project)).toBe(true);
  expect(hasActivity({ ...project, title: "" })).toBe(false);
  expect(renderToStaticMarkup(<Overview goal={idle} board={board} />)).toBe("");
  expect(renderToStaticMarkup(<Overview goal={project} board={v1} />)).toBe("");
  const html = renderToStaticMarkup(<Overview goal={project} board={board} />);
  expect(html).toContain("Нет доступа");
  expect(html).toContain("&lt;script&gt;draft&lt;/script&gt;");
  expect(html).not.toContain("<script>");
  expect(html).not.toContain("Вёрстка");
  expect(html).toContain("1 / 4");
});

test("a proposed board has no arbitrary data, markup, or ambiguous primary", () => {
  expect(decode(board)?.board).toEqual(board);
  expect(boardInstructions()).toContain("plain text");
  for (const invalid of [
    { ...board, label: "<title>" },
    { ...board, glyph: "foreign" },
    { ...board, primary: "issues" },
    { ...board, primary: "unknown" },
    { ...board, blocks: [tasks, tasks] },
    { ...board, blocks: [{ ...tasks, value: 123 }] },
    { ...board, blocks: [{ ...tasks, source: "active" }] },
    { ...board, blocks: [{ ...tasks, source: "__proto__" }] },
  ]) {
    expect(normaliseBoard(invalid)).toEqual(emptyBoard());
    expect(decode(invalid)).toBeUndefined();
  }
});

test("a board is proposed as every command is, with words around it or in a fence", () => {
  const command = JSON.stringify({ action: "board", answer: "Look at the summary.", board });
  expect(boardReply(command, "bad")).toEqual({ text: "Look at the summary.", board });
  expect(boardReply(`Done.\n\`\`\`json\n${command}\n\`\`\``, "bad")).toEqual({ text: "Done.\n\nLook at the summary.", board });
  expect(boardReply(command.slice(0, -1), "bad")).toEqual({ text: "bad" });
});

test("a module proposed beside a board is not lost with it", () => {
  const command = JSON.stringify({ action: "board", answer: "Look at the summary.", board });
  const module = '{"action":"project_tool","name":"Digest"}';
  const text = `${module}\n\nLook at the summary.`;
  expect(boardReply(`${module}\n${command}`, "bad")).toEqual({ text, board });
  expect(boardReply(`${command}\n${module}`, "bad")).toEqual({ text, board });
  expect(boardReply(`\`\`\`json\n${command}\n\`\`\`\n${module}`, "bad")).toEqual({ text, board });
  // A board that cannot be read takes nothing with it.
  const broken = JSON.stringify({ action: "board", answer: "Look.", board: { v: 3 } });
  expect(boardReply(`${module}\n${broken}`, "bad")).toEqual({ text: `${module}\n\nbad` });
});

test("the words beside a proposed board are any message of the chat", () => {
  for (const answer of ["Собрала сводку:\n\n- `results`: готовое\n- <b> не трогаю", "Готово 👨\u200d💻", "Да. ".repeat(300).trim()])
    expect(boardReply(JSON.stringify({ action: "board", answer, board }), "bad")).toEqual({ text: answer, board });
  expect(boardReply(JSON.stringify({ action: "board", answer: " ", board }), "bad")).toEqual({ text: "bad" });
});

test("a reply whose JSON only has a board of its own stays as it is", () => {
  const reply = 'Put this in the settings:\n```json\n{"board":"arduino:uno"}\n```';
  expect(boardReply(reply, "bad")).toEqual({ text: reply });
  expect(boardReply('{"board": arduino}', "bad")).toEqual({ text: '{"board": arduino}' });
});

test("a saved reply with a board shows its words, not its JSON", () => {
  expect(boardReply(JSON.stringify({ answer: "Смотрите сводку.", board }), "bad")).toEqual({ text: "Смотрите сводку.", board });
  expect(boardReply('{"answer":"x","board":{"v":3}}', "bad")).toEqual({ text: "bad" });
  expect(boardReply("Обычный ответ", "bad")).toEqual({ text: "Обычный ответ" });
});

test("a model proposal may leave optional text empty and name its primary block by kind", () => {
  const raw = {
    ...board,
    primary: "progress",
    blocks: [
      { ...tasks, description: "", caption: "" },
      { id: "issues", kind: "list", source: "blocked", title: "Нужна помощь", caption: "" },
    ],
  };
  const decoded = decode(raw)!.board;
  expect(decoded.primary).toBe("steps");
  expect(decoded.blocks).toEqual([
    tasks,
    { id: "issues", kind: "list", source: "blocked", title: "Нужна помощь" },
  ]);
  expect(normaliseBoard(raw)).toEqual(emptyBoard());
});

test("a board's words may hold an emoji joined of several signs", () => {
  const joined = { ...board, label: "Crew \u{1F469}\u200d\u{1F680}" };
  expect(decode(joined)).toMatchObject({ board: joined });
});

test("model tidying guesses nothing: unknown keys, ambiguity and title lookups still fail", () => {
  for (const invalid of [
    { ...board, blocks: [{ ...tasks, value: 1, description: "" }] },
    { ...board, primary: "progress", blocks: [tasks, { ...tasks, id: "more" }] },
    { ...board, primary: "metric" },
    { ...board, primary: "Принятые поручения" },
    { ...board, blocks: [{ ...tasks, title: "" }] },
  ]) {
    expect(decode(invalid)).toBeUndefined();
  }
});

test("localized idle display has one discussion action, no menu or fictitious progress", () => {
  for (const [language, label] of [
    ["en", "Defining the goal…"],
    ["ru", "Определяем цель…"],
    ["pt-BR", "Definindo a meta…"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Goals paused onDiscuss={() => {}} />
      </LocaleProvider>,
    );
    expect(html).toContain(label);
    expect(html).toContain('data-paused="true"');
    expect(html.match(/<button/g)).toHaveLength(1);
    expect(html).not.toMatch(/Goals|<progress|dialog/);
  }
});
