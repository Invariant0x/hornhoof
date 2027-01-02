import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { words } from "../ui/web/copy";
import { commands } from "../ui/web/commands";
import { Commands, Row } from "../ui/web/AccessSwitch";

const shown = (state: "off" | "asked" | "on") =>
  renderToStaticMarkup(<LocaleProvider initial="ru"><Row state={state} onFlip={() => {}} /></LocaleProvider>);

test("the card says that it is connecting only until the helper has come", () => {
  expect(shown("off")).toContain('aria-checked="false"');
  expect(shown("off")).not.toContain(words.ru.connecting);
  expect(shown("asked")).toContain(words.ru.connecting);
  expect(shown("on")).toContain('aria-checked="true"');
  expect(shown("on")).not.toContain(words.ru.connecting);
});

test("the record says who ran which command and how it ended", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru"><Commands log={[{ at: 1, agent: "Лара", command: "uname -a", ended: "exit 0" }]} /></LocaleProvider>,
  );
  expect(html).toContain("<strong>Лара</strong><span>uname -a · exit 0</span>");
  const gone = renderToStaticMarkup(
    <LocaleProvider initial="ru"><Commands log={[{ at: 1, agent: "Лара", command: "sleep 9", ended: "the computer went away" }]} /></LocaleProvider>,
  );
  expect(gone).toContain("sleep 9 · компьютер пропал из сети");
});

test("a computer that did not answer is told what to run", () => {
  const server = "ab".repeat(32);
  const [unix, windows] = commands("m1", { server, installer: "https://kit.example" }, "2.0.27");
  expect(unix!.line).toBe("curl -fsS 'https://kit.example/install.sh' | bash -s -- 'https://kit.example' access allow hornhoof-node-abababababababab");
  expect(windows!.line).toContain("'access' 'allow' 'hornhoof-node-abababababababab'");
  // Nothing that could break out of the line.
  expect(commands("m1", { server, installer: "https://kit.example';rm -rf ~'" }, "2.0.27")).toEqual([]);
});

test("the ship's own computer gets whole lines of the ship's own release, with nothing to edit", () => {
  const release = "https://github.com/Invariant0x/hornhoof/releases/download/v2.0.27/hornhoof-2.0.27";
  const [unix, windows] = commands("", {}, "2.0.27");
  expect(unix!.line).toBe(`curl -fsSL ${release}-$(uname | sed 's/Darwin/macos/;s/Linux/linux/')-$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/').sh | sh -s -- access allow`);
  expect(windows!.line).toContain(`Invoke-RestMethod "${release}-windows-$($env:PROCESSOR_ARCHITECTURE.ToLower()).ps1" -OutFile $f`);
  expect(windows!.line).toContain("-File $f access allow");
  // No version, or one that could break out of the line: no line at all.
  expect(commands("", {}, "")).toEqual([]);
  expect(commands("", {}, "2.0.27;rm -rf ~")).toEqual([]);
});

test("a ship installed under its own name is named in the line", () => {
  const [unix, windows] = commands("", {}, "2.0.27", "my-ship");
  expect(unix!.line).toMatch(/ access allow hornhoof-my-ship$/);
  expect(windows!.line).toMatch(/-File \$f access allow hornhoof-my-ship$/);
  // The default installation needs no name, and nothing that could break out of the line gets in.
  for (const name of ["trading", "", "a;rm -rf ~"]) {
    expect(commands("", {}, "2.0.27", name)[0]!.line).toMatch(/ access allow$/);
  }
});
