import { describe, expect, it } from "vitest";
import indexHtml from "./index.html?raw";
import accessSrc from "./Access.tsx?raw";
import previewStyles from "./preview.module.css";
import previewSrc from "./preview.tsx?raw";
import { cleanReloadParam, isChunkLoadError } from "./ShellBoundary";
import { words } from "./words";
import { officerWords } from "../../slices/shared/first-officer/ui/web";
import { boardWords } from "../../slices/shared/goals/ui/web";
import { taskWords } from "../../slices/shared/assignments/ui/web";


describe("host structured actions and consent", () => {
  it("wires the plan card and the meeting call contract in the sources", () => {
    expect(previewSrc).toContain('const open = !!plan && read("planShown") !== plan.id;');
    expect(previewSrc).toContain("started: inFlight");
    expect(previewSrc).toContain("flightStarted={inFlight}");
    expect(previewSrc).toContain("hosted ? 0 : readFlightSeconds()");
    expect(previewSrc).toContain("started && confirmed && !!purpose.title.trim()");
    // F75: pause and resume are offered from the server's decision (only the local owner), never from `owner`,
    // so a remote owner does not get a pause button that does nothing.
    expect(previewSrc).toContain("canPause={inFlight && clock.canControl}");
    expect(previewSrc).toContain("onResume={clock.canControl ? () => clock.request(false) : undefined}");
    expect(previewSrc).not.toContain("owner && clock.ready");
    expect(previewSrc).toContain("connectSubscription={!connected && canLink");
    expect(previewSrc).not.toContain("mission.thread?.history?.length");
    expect(previewSrc).not.toContain("${history.length}_${lastLine");

    // Meeting dedupe ID stays stable and displayMessage stays clean user/task text (the delivery rules: inbox/tests/hostInbox.source.test.ts)

    // No duplicated CTA .connect rule left over in preview.module.css
    expect("connect" in previewStyles).toBe(false);
    expect(previewStyles.discussion).toBeDefined();
  });

  it("passes no fixed first officer portrait to the entry screens", () => {
    // Entry screens pass no fixed first officer portrait
    expect(accessSrc).not.toMatch(/portrait\s*=/);
    expect(previewSrc).toContain('portrait=""');
    expect(previewSrc).not.toMatch(/<Intro[\s\S]*?portrait=/);
  });
});

describe("host copy hygiene", () => {
  it("keeps localized host words free of hardcoded person names", () => {
    for (const dict of [words, officerWords, boardWords, taskWords].flatMap((copy) => Object.values(copy))) {
      for (const value of Object.values(dict)) {
        expect(value).not.toMatch(/\b(?:Mira|Мира|Миры)\b/u);
      }
    }
  });
});

describe("shell startup fallback, fragment preservation and boundary helpers", () => {
  it("strips obsolete launch parameters while preserving single-use URL fragments", () => {
    expect(cleanReloadParam("https://ship.local/?v=0.3.3#/crew")).toBe("/crew");
    expect(cleanReloadParam("https://ship.local/#/crew/subscriptions")).toBe("/crew/subscriptions");
    expect(cleanReloadParam("file:///Downloads/bridge.html#/crew")).toBeNull();
    expect(cleanReloadParam("https://ship.local/?v=0.3.3#login=abc")).toBe("/#login=abc");
    expect(cleanReloadParam("https://ship.local/?reloadBuild=1700#invite=abc123")).toBe("/#invite=abc123");
    expect(cleanReloadParam("https://ship.local/?foo=1&reloadBuild=1700#login=secret")).toBe(
      "/?foo=1#login=secret",
    );
    expect(cleanReloadParam("https://ship.local/#login=secret")).toBeNull();
  });

  it("classifies lazy chunk and preload failures without false positives", () => {
    expect(isChunkLoadError(new Error("Failed to fetch dynamically imported module: /assets/x.js"))).toBe(
      true,
    );
    expect(isChunkLoadError(new TypeError("Importing a module script failed."))).toBe(true);
    expect(isChunkLoadError(new Error("Unable to preload CSS for /assets/x.css"))).toBe(true);
    expect(isChunkLoadError(new Error("Regular render bug"))).toBe(false);
  });

  it("keeps root index.html offline-safe with noscript and startup deadline and keeps preview free of legacy portrait/bridge casts", () => {
    expect(indexHtml).toContain("<noscript>");
    expect(indexHtml).toContain("hh-center");
    expect(indexHtml).toContain("DEADLINE_MS");
    expect(indexHtml.replaceAll("http://www.w3.org/2000/svg", "")).not.toMatch(/https?:\/\//i);

    expect(accessSrc).not.toContain("mira.png");
    expect(previewSrc).not.toContain("mira.png");
    expect(previewSrc).not.toContain("HostBridge");
    expect(previewSrc).not.toContain("LEGACY_FLIGHT_KEY");
    expect(previewSrc).toContain("onSendToPhone");
  });
});

describe("host wiring of the team", () => {
  it("enforces host pause on team updates, preloads departments for the owner, preserves state on error, and leaves the team panel free of game and department management", () => {
    expect(previewSrc).toMatch(/function updateTeam\(input: Directory\)\s*\{\s*if \(paused\) return;/);
    // The groups follow a move to another department once the server has it.
    expect(previewSrc).toMatch(/return saveTeam\(server, data\)\.then\(\(kept\) => \{[^}]*if \(kept\) groups\.reread\(\);/);
    expect(previewSrc).toMatch(
      /if \(!server \|\| !owner\) return;\s+const ctrl = new AbortController\(\);\s+void fetchDepartments\(ctrl\.signal\)[\s\S]*setDepartments\(state\.departments\)/,
    );
    expect(previewSrc).toMatch(/const departmentNames = useMemo\(\(\) => departments\.map\(\(d\) => d\.name\), \[departments\]\)/);
    expect(previewSrc).not.toMatch(/<Skills\b/);
    expect(previewSrc).not.toMatch(/departmentsPanel=|lifePanel=|<Departments\b/);
  });
});

describe("a goal from another window", () => {
  it("starts the flight here too", () => {
    expect(previewSrc).toMatch(/markConfirmed\(!!next\?\.confirmed\);\n[^\n]*\n\s*if \(hasStarted\(next, true, false, false\)\) markStarted\(true\);/);
  });
});
