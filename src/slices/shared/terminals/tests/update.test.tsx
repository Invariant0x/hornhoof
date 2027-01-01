import type { ClientVersion } from "@contract";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { copy } from "../ui/web/copy";
import { cliVersion } from "../ui/web/update";
import { Details } from "../ui/web/view";

const languages = ["en", "ru", "pt-BR"] as const;
const clients = (more: Partial<ClientVersion> = {}): ClientVersion[] => [
  { client: "claude", inUse: "2.1.355", state: "current", ...more },
];

test("F94: the version in use stands beside the CLI's name", () => {
  expect(cliVersion("Claude", clients(), copy.ru)).toEqual({ version: "2.1.355" });
  const html = renderToStaticMarkup(
    <Details provider="Claude" view={{ phase: "live", screen: { write: false } }} machine="Keel" version="2.1.355" />,
  );
  expect(html).toContain(">Claude Code 2.1.355<");
  expect(cliVersion("Codex", clients({ client: "codex" }), copy.en).version).toBe("2.1.355");
  expect(cliVersion("GLM", clients({ client: "opencode" }), copy.en).version).toBe("2.1.355");
});

test("F94: nothing is said without the owner's data or a row of the CLI", () => {
  expect(cliVersion("Claude", undefined, copy.en)).toEqual({});
  expect(cliVersion("Kimi", clients(), copy.en)).toEqual({});
  expect(cliVersion(undefined, clients(), copy.en)).toEqual({});
});

test.each(languages)("F94 %s: a client that is coming or could not be fetched is said", (language) => {
  const words = copy[language];
  expect(cliVersion("Claude", clients({ inUse: null, state: "downloading" }), words).note)
    .toBe(words.updateDownloading.replace("{name}", "Claude Code").replace("{v}", ""));
  expect(cliVersion("Claude", clients({ inUse: null, state: "failed" }), words)).toEqual({ note: words.updateFailed });
});
