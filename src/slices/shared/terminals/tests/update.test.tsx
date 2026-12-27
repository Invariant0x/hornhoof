import type { ClientUpdates, ClientVersion } from "@contract";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { copy } from "../ui/web/copy";
import { Frame } from "../ui/web/frame";
import { cliVersion } from "../ui/web/update";
import { Details, UpdateButton } from "../ui/web/view";

const languages = ["en", "ru", "pt-BR"] as const;
const row = (more: Partial<ClientVersion> = {}): ClientVersion => ({
  client: "claude",
  inUse: "2.1.355",
  available: "2.1.360",
  state: "available",
  error: null,
  ...more,
});
const updates = (more: Partial<ClientVersion> = {}, pressed?: ClientUpdates["pressed"]): ClientUpdates => ({
  clients: [row(more)],
  line: null,
  restarts: 0,
  update: vi.fn(),
  pressed,
});

test("F94: the version in use stands beside the CLI's name; a newer one is offered", () => {
  expect(cliVersion("claude", updates(), copy.ru)).toEqual({ client: "claude", version: "2.1.355", offer: "2.1.360" });
  const html = renderToStaticMarkup(
    <Details view={{ phase: "live", screen: { cols: 1, rows: 1, historyLines: 0, kind: "claude", busy: false } }} machine="Keel" version="2.1.355" />,
  );
  expect(html).toContain(">Claude Code 2.1.355<");
  expect(cliVersion("plan", updates({ client: "codex" }), copy.en).offer).toBe("2.1.360");
  expect(cliVersion("glm", updates({ client: "opencode" }), copy.en).offer).toBe("2.1.360");
});

test("F94: no button when nothing is newer, for an unsupported client, without the owner's data or a CLI", () => {
  for (const more of [
    { state: "current" as const, available: "2.1.355" },
    { state: "current" as const, available: null },
    { state: "unsupported" as const },
    { state: "downloading" as const },
  ]) {
    const shown = cliVersion("claude", updates(more), copy.en);
    expect([shown.offer, shown.note]).toEqual([undefined, undefined]);
  }
  expect(cliVersion("claude", undefined, copy.en)).toEqual({});
  expect(cliVersion("kimi", updates(), copy.en)).toEqual({});
  expect(cliVersion(undefined, updates(), copy.en)).toEqual({});
});

test.each(languages)("F94 %s: a press says it downloads, then that the turn ends first", (language) => {
  const words = copy[language];
  const at = (phase: "downloading" | "after_turn") =>
    cliVersion("claude", updates({}, { client: "claude", phase }), words);
  expect(at("downloading")).toMatchObject({ offer: undefined, note: words.updateDownloading.replace("{name}", "Claude Code").replace("{v}", "2.1.360") });
  expect(at("after_turn").note).toBe(words.updateAfterTurn.replace("{v}", "2.1.360"));
  expect(at("after_turn").note).not.toContain("{v}");
});

test.each(languages)("F94 %s: each failure has its own sentence and says the agent goes on", (language) => {
  const words = copy[language];
  const stays = words.updateStays.replace("{v}", "2.1.355");
  const notes = (
    [
      ["client_update_download", words.updateDownload, "2.1.360"],
      ["client_update_integrity", words.updateIntegrity, "2.1.360"],
      ["client_update_no_space", words.updateNoSpace, "2.1.360"],
      ["client_update_unfit", words.updateUnfit, undefined],
      // The same words, and the button stays: the trial is made again.
      ["client_update_silent", words.updateUnfit, "2.1.360"],
    ] as const
  ).map(([error, sentence, offer]) => {
    const shown = cliVersion("claude", updates({ state: "failed", error }), words);
    expect([shown.note, shown.offer]).toEqual([sentence + " " + stays, offer]);
    return shown.note;
  });
  expect(new Set(notes).size).toBe(4);
  // The command itself did not reach the server.
  const lost = cliVersion("claude", updates({ inUse: null }, { client: "claude", phase: "failed" }), words);
  expect(lost.note).toBe(words.updateFailed + " " + words.updateStaysAny);
  // A press that failed can be made again without a reload, and an unfit version still cannot.
  const pressed = (row: object) => cliVersion("claude", updates(row, { client: "claude", phase: "failed" }), words).offer;
  expect([pressed({}), pressed({ state: "failed", error: "client_update_download" }), pressed({ state: "failed", error: "client_update_unfit" })])
    .toEqual(["2.1.360", "2.1.360", undefined]);
});

test.each(languages)("F94 %s: the update button is named in full, the reload is an icon with its name", (language) => {
  const words = copy[language];
  const html = renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Frame name="Lara" state="live" stateName="live" placement="page" onRefresh={vi.fn()} action={<UpdateButton version="2.1.360" onPress={vi.fn()} />}>
        <div />
      </Frame>
    </LocaleProvider>,
  );
  const name = words.updateTo.replace("{v}", "2.1.360");
  expect(html).toContain(`aria-label="${name}"`);
  expect(html.indexOf(name)).toBeLessThan(html.indexOf(`aria-label="${words.refresh}"`));
  const reload = html.slice(html.indexOf(`aria-label="${words.refresh}"`));
  expect(reload.slice(0, reload.indexOf("</button>"))).not.toContain("<span");
});

test("F94: the header names the version of the running line, the offer is judged by the one in use", () => {
  const running = (version: string, client: "claude" | "codex" = "claude") => ({ client, version });
  const old = { ...updates({ inUse: "2.1.360", state: "current" }), line: running("2.1.355") };
  expect(cliVersion("claude", old, copy.en)).toMatchObject({ version: "2.1.355", offer: undefined });
  expect(cliVersion("claude", { ...updates(), line: running("2.1.300") }, copy.en)).toMatchObject({
    version: "2.1.300",
    offer: "2.1.360",
  });
  expect(cliVersion("claude", { ...updates(), line: running("9", "codex") }, copy.en).version).toBe("2.1.355");
});
