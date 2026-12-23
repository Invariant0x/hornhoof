import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import { DepartmentCard } from "../ui/web/DepartmentCard";
import { parseCheck } from "../ui/web/check";
import { copy } from "../ui/web/copy";
import type { Department } from "../ui/web/client";

const digest = `sha256:${"ab".repeat(32)}`;

test("parseCheck gives a whole check or nothing", () => {
  expect(parseCheck(digest, "sh\nrun-tests.sh", "120")).toEqual({
    image: digest,
    command: ["sh", "run-tests.sh"],
    timeoutSec: 120,
  });
  // The ends are trimmed, blank lines are no argument, the limits themselves are allowed.
  expect(parseCheck(` ${digest} `, "\nmake\n\ntest\n", " 900 ")?.command).toEqual(["make", "test"]);
  expect(parseCheck(digest, "x", "1")?.timeoutSec).toBe(1);
  expect(parseCheck(digest, Array.from({ length: 32 }, () => "a".repeat(256)).join("\n"), "5")).not.toBeNull();
  const bad: [string, string, string][] = [
    ["shop:latest", "x", "5"],
    [`sha256:${"AB".repeat(32)}`, "x", "5"],
    [`sha256:${"ab".repeat(31)}`, "x", "5"],
    [`sha256:${"ab".repeat(33)}`, "x", "5"],
    [digest, "", "5"],
    [digest, "\n\n", "5"],
    [digest, Array.from({ length: 33 }, () => "a").join("\n"), "5"],
    [digest, "a".repeat(257), "5"],
    [digest, "a\u0000b", "5"],
    [digest, "a\tb", "5"],
    [digest, "x", ""],
    [digest, "x", "0"],
    [digest, "x", "901"],
    [digest, "x", "-1"],
    [digest, "x", "1.5"],
    [digest, "x", "abc"],
  ];
  for (const [image, command, timeout] of bad) {
    expect(parseCheck(image, command, timeout), `${image.slice(0, 12)} | ${command.slice(0, 12)} | ${timeout}`).toBeNull();
  }
});

const repo = { id: "repo-1", name: "Shop", url: "https://github.com/acme/shop.git", branch: "main", folder: "shop", createdAt: 1, updatedAt: 1 };

function render(dept: Department, owner: boolean, locale: "en" | "ru" | "pt-BR") {
  return renderToStaticMarkup(
    <LocaleProvider initial={locale}>
      <DepartmentCard
        dept={dept}
        revision={4}
        owner={owner}
        paused={false}
        busy={false}
        members={[]}
        agents={[]}
        t={copy[locale]}
        run={async () => {}}
        apply={() => {}}
      />
    </LocaleProvider>,
  );
}

const base: Department = {
  id: "d3",
  name: "Dev",
  purpose: "",
  resourceMode: "shared",
  workstationState: "active",
  permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] },
  queue: [],
  repositories: [repo],
  history: [],
  createdAt: 1,
  updatedAt: 1,
};

test("the owner sees the check form of a repository in every language; a repository without one says it has none", () => {
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const t = copy[locale];
    const html = render(base, true, locale);
    for (const word of [t.checkTitle, t.checkNone, t.checkImage, t.checkCommand, t.checkTimeout, t.saveCheck]) {
      expect(word, `${locale}`).toBeTruthy();
      expect(html).toContain(word.replace(/&/g, "&amp;"));
    }
    // Nothing to clear when there is no check.
    expect(html).not.toContain(t.clearCheck);
  }
});

test("a repository with a check shows its image and timeout to everyone, the form and the clear button to the owner only", () => {
  const checked: Department = {
    ...base,
    repositories: [{ ...repo, checkImage: digest, checkCommand: ["sh", "run-tests.sh"], checkTimeoutSec: 120 }],
  };
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const t = copy[locale];
    const member = render(checked, false, locale);
    expect(member).toContain(digest);
    expect(member).toContain("120");
    expect(member).not.toContain(t.checkNone);
    expect(member).not.toContain(t.saveCheck);
    expect(member).not.toContain(t.clearCheck);
    const owner = render(checked, true, locale);
    expect(owner).toContain(digest);
    expect(owner).toContain(t.saveCheck);
    expect(owner).toContain(t.clearCheck);
    expect(owner).not.toContain(t.checkNone);
  }
  // A repository of a server that knows no check is the same as one without.
  expect(render(base, false, "ru")).toContain(copy.ru.checkNone);
});
