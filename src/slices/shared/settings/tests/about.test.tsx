import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import View, { AboutSheet, LimitsEditor } from "../ui/web/view";
import viewSource from "../ui/web/view.tsx?raw";
import { copy } from "../ui/web/labels";
import { aboutState, initialLimits, installCommand } from "../ui/web/model";

// F65: the version page, the member's entry, an older server's answer and the draft that survives the page of the version.
const languages = ["en", "ru", "pt-BR"] as const;
const page = (language: (typeof languages)[number], node: React.ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

describe("the page of the version", () => {
  it("is loading, a version or an error, decided by one function", () => {
    expect(aboutState(undefined)).toEqual({ kind: "loading" });
    expect(aboutState({ version: " 0.3.3 " })).toEqual({ kind: "version", text: "0.3.3" });
    for (const reply of [null, {}, { version: "" }, { version: "  " }, { version: 3 }, { version: { a: 1 } }])
      expect(aboutState(reply), JSON.stringify(reply)).toEqual({ kind: "error" });
  });

  it("shows the state in every language and offers «Try again» only for an error", () => {
    for (const language of languages) {
      const t = copy[language];
      const loading = page(language, <AboutSheet state={{ kind: "loading" }} onRetry={() => {}} />);
      expect(loading, language).toContain(t.loading);
      expect(loading, language).not.toContain("<button");
      const shown = page(language, <AboutSheet state={{ kind: "version", text: "0.3.3" }} onRetry={() => {}} />);
      expect(shown, language).toContain(t.version + " · 0.3.3");
      expect(shown, language).not.toContain("<button");
      const failed = page(language, <AboutSheet state={{ kind: "error" }} onRetry={() => {}} />);
      expect(failed, language).toContain(t.versionError);
      expect(failed, language).toMatch(new RegExp("<button[^>]*>" + t.retry));
    }
  });

  it("has the button for updates only for whoever may read their state", () => {
    const update = { current: "0.3.3", available: null, fullInstall: false, auto: false, installing: false, waiting: false, error: null };
    for (const language of languages) {
      const version = { kind: "version", text: "0.3.3" } as const;
      expect(page(language, <AboutSheet state={version} onRetry={() => {}} check={null} />), language).not.toContain("<button");
      const check = { update, outcome: undefined, check: () => {}, install: () => {} };
      expect(page(language, <AboutSheet state={version} onRetry={() => {}} check={check} />), language)
        .toContain(copy[language].checkUpdates);
    }
  });

  it("names the sources of the 3D world only where there is one", () => {
    for (const language of languages) {
      const about = (credits?: string) => page(language, <AboutSheet state={{ kind: "loading" }} onRetry={() => {}} credits={credits} />);
      expect(about(), language).not.toContain(copy[language].credits);
      expect(about("/world/assets/credits.txt"), language).toMatch(new RegExp('href="/world/assets/credits.txt"[^>]*>' + copy[language].credits + "<"));
    }
  });

  it("links to the project in a new tab without handing over the opener", () => {
    for (const language of languages) {
      const html = page(language, <AboutSheet state={{ kind: "loading" }} onRetry={() => {}} />);
      const link = /<a [^>]*>/.exec(html)?.[0] ?? "";
      expect(link, language).toContain('href="https://github.com/Invariant0x/hornhoof"');
      expect(link, language).toContain('target="_blank"');
      expect(link, language).toContain('rel="noopener noreferrer"');
      expect(html, language).toContain(copy[language].github);
    }
  });
});

describe("a member's entry is checked apart from the owner's", () => {
  it("shows no Docker, no host name, no limits and no installation in any language", () => {
    for (const language of languages) {
      const t = copy[language];
      const html = page(language, <View hosted participant value={{ name: "Маяк", motion: true }} onSave={() => true} />);
      expect(html, language).not.toContain("Docker");
      for (const word of [t.machine, t.instance, t.cpu, t.memory, t.disk, t.gib, t.resource, "%"])
        expect(html, `${language}: ${word}`).not.toContain(word);
    }
  });

  it("asks the installation only from the Docker tab, which only an owner of a hosted project can open", () => {
    expect(viewSource.match(/api<Installation>\(/g)).toHaveLength(1);
    const docker = viewSource.slice(viewSource.indexOf("function Docker()"), viewSource.indexOf("export function LimitsEditor"));
    expect(docker).toContain("api<Installation>(address, ");
    expect(viewSource).toMatch(/const mayRead = hosted && !participant;/);
    expect(viewSource.match(/<Docker \/>/g)).toHaveLength(1);
    expect(viewSource).toMatch(/\{mayRead && docker \? \(\s*<Docker \/>/);
  });
});

describe("an older or odd server's answer is never turned into a number or a command", () => {
  const replies: [string, string][] = [
    ["no fields at all", "{}"],
    ["numbers as text", '{"instance":"keel","cpuPercent":"50","ramPercent":"60","quotaBytes":"21474836480"}'],
    ["negative values", '{"instance":"keel","cpuPercent":-50,"ramPercent":-1,"quotaBytes":-21474836480}'],
    ["fractions", '{"instance":"keel","cpuPercent":50.5,"ramPercent":60.5,"quotaBytes":0.5}'],
    ["a quota that is not finite", '{"instance":"keel","cpuPercent":50,"ramPercent":60,"quotaBytes":1e999}'],
    ["a quota beyond exact integers", '{"instance":"keel","cpuPercent":50,"ramPercent":60,"quotaBytes":1e300}'],
    ["a host name that is not text", '{"instance":"keel","machine":{"x":1}}'],
    ["an installation id that is not text", '{"instance":5,"machine":"Mac"}'],
  ];

  it("gives empty limits and no command", () => {
    for (const [what, reply] of replies) {
      const data = JSON.parse(reply);
      const limits = initialLimits(data);
      expect(limits.disk, what).toBe("");
      expect(installCommand(data.instance, limits, "2.1.1"), what).toBeUndefined();
    }
  });

  it("is drawn as «no data»: no crash, no stray number, no infinity, no copyable command", () => {
    for (const [what, reply] of replies) {
      const html = page("en", <LimitsEditor data={JSON.parse(reply)} />);
      expect(html, what).not.toContain("<code");
      // The inputs hold only what the answer gave as valid; the quota row says «no data» and nothing is made up for it.
      const limits = initialLimits(JSON.parse(reply));
      const inputs = [...html.matchAll(/<input[^>]*value="([^"]*)"/g)].map((m) => m[1]);
      expect(inputs, what).toEqual([limits.cpu, limits.memory, ""]);
      const text = html.replace(/<[^>]*>/g, " ");
      expect(text, what).not.toMatch(/∞|Infinity|NaN|e\+|0\.5|-\d|\[object/);
      expect(text, what).toMatch(new RegExp(copy.en.disk + "\\s+" + copy.en.unknown));
    }
  });
});

it("About remains a separate screen without the general controls", () => {
  const about = page("en", <View hosted about />);
  expect(about).toContain(copy.en.github);
  expect(about).not.toContain('role="switch"');
  expect(about).not.toContain("Docker");
});
