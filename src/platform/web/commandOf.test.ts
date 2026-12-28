import { describe, expect, test } from "vitest";
import { commandOf } from "./api";

// The same answers as `app-platform`'s `blocks` reads in its tests.
const act = '{"action":"a","text":"``` ` }"}';

describe("commandOf", () => {
  test.each([
    ["bare", act, ""],
    ["in a line", `Done. ${act} Bye.`, "Done.\n\nBye."],
    ["fenced alone", `Run:\n\`\`\`json\n${act}\n\`\`\`\nBye.`, "Run:\n\nBye."],
    ["fence opened in a line", `Run: \`\`\`json\n${act}\n\`\`\``, "Run:"],
    ["closing fence after it", `\`\`\`json\n${act}\`\`\`\nBye.`, "Bye."],
    ["fenced as JSON", `Done.\n\`\`\`JSON\n${act}\n\`\`\``, "Done."],
    ["alone in a fence of another language", `\`\`\`text\n${act}\n\`\`\``, ""],
    ["in a longer fence with a language", `Run:\n\`\`\`\`c++\n${act}\n\`\`\`\`\nBye.`, "Run:\n\nBye."],
    ["alone in backticks", `\`${act}\``, ""],
    ["alone on a line in backticks", `Run:\n  \`\`${act}\`\` \nBye.`, "Run:\n\nBye."],
    ["in backticks as an item", `- \`\`${act}\`\``, "-"],
    ["in backticks with a dot", `1. \`\`${act}\`\`.`, "1.\n\n."],
    [
      "between two other fences",
      `\`\`\`sh\nls\n\`\`\`\n${act}\n\`\`\`\nend\n\`\`\``,
      "```sh\nls\n```\n\n```\nend\n```",
    ],
    ["several in a fence", `\`\`\`\n${act}\n${act}\n\`\`\``, ""],
    ["fence left open", `Run:\n\`\`\`json\n${act}`, "Run:"],
    ["after inline code", `Use \`x\`. ${act}`, "Use `x`."],
    ["after a fence of words", `\`\`\`sh\nls\n\`\`\`\n${act}`, "```sh\nls\n```"],
  ])("a command %s is read", (_, answer, words) => {
    expect(commandOf(answer)).toEqual({ words, command: act });
  });

  test("a fence with other text in it is carried out all the same", () => {
    expect(commandOf(`\`\`\`text\nrun:\n${act}\n\`\`\``)?.command).toBe(act);
  });

  test.each([
    ["in backticks", `Like \`${act.replaceAll("`", "")}\` this.`],
    ["in double backticks", `Like \`\`${act}\`\` this.`],
    ["in backticks before words", `\`${act.replaceAll("`", "")}\` is how.`],
    ["two in backticks on a line", `\`${act.replaceAll("`", "")}\` \`${act.replaceAll("`", "")}\``],
    ["inside another object", `{"note":${act}}`],
  ])("one %s is words", (_, answer) => {
    expect(commandOf(answer)).toBeUndefined();
  });
});
