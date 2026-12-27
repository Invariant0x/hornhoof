import { describe, expect, it } from "vitest";
import type { Directory } from "@contract";
import { confirmSubscription, goneIds, initialTeam, officer, officerOf } from "../../slices/shared/crew/ui/web";
import { officerSeat, withOfficer, opensOfficerChat } from "../../slices/shared/first-officer/ui/web";
import { afterWizard } from "../../slices/shared/welcome/ui/web";
import previewSrc from "./preview.tsx?raw";

// Where the host goes when the welcome wizard ends (F02): one decision, afterWizard, over the officer's seat as the host
// sees it once the crew is made. A dismissed or excluded officer is never brought back by a connected subscription.
const account = { id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x" } as const;
const crew: Directory = { ...initialTeam(), machines: [{ id: "x", name: "Home", platform: "linux", online: true }] };

/** What finish() does with a directory: seat the officer if the seat is empty, then ask afterWizard. */
function endOf(data: Directory, dismissed: readonly string[], connected: boolean) {
  const seated = withOfficer(data, dismissed, () => officer("ru", data));
  return afterWizard({ connected, officer: officerSeat(seated, goneIds(seated, dismissed)) });
}

describe("the end of the wizard, on the real functions", () => {
  it("a connected subscription does not bring back a dismissed officer: to the board", () => {
    const { directory, bind } = confirmSubscription(crew, account, "p", "ru");
    expect(bind).toBe(true);
    expect(directory.members.some((m) => m.id === "mira")).toBe(true);
    expect(endOf(directory, ["mira"], bind)).toBe("board");
  });

  it("a connected subscription with the officer aboard or the seat empty: to the officer", () => {
    const { directory, bind } = confirmSubscription(crew, account, "p", "ru");
    expect(endOf(directory, [], bind)).toBe("officer");
    expect(endOf(crew, [], true)).toBe("officer");
  });

  it("an excluded officer and a skipped connection: to the board", () => {
    const { directory } = confirmSubscription(crew, account, "p", "ru");
    const excluded = {
      ...directory,
      members: directory.members.map((m) => (m.id === "mira" ? { ...m, excluded: { at: 1, by: "captain" } } : m)),
    };
    expect(endOf(excluded, [], true)).toBe("board");
    expect(endOf(crew, [], false)).toBe("board");
    expect(endOf(directory, [], false)).toBe("board");
  });
});

describe("finish() in the host goes by afterWizard and has no second road", () => {
  const finish = previewSrc.slice(previewSrc.indexOf("async function finish("), previewSrc.indexOf("/** `false`: the crew was not written"));

  it("asks afterWizard with the officer's seat, and opens the officer's chat in one place", () => {
    expect(finish).not.toBe("");
    expect(finish).toMatch(/afterWizard\(\{[^}]*officerSeat\(/);
    expect(finish).not.toMatch(/if \(ask\) dispatch/);
    expect(finish).not.toMatch(/if \(ask && !confirmed\)/);
    expect(finish.match(/dispatch\(\{ view: "talk", id: officerId \}\)/g)).toHaveLength(1);
  });
});

/** What the first-run effect (F54, preview.tsx) does in a given state: the officer's chat opens for an officer who is aboard. */
function firstRunOpens(data: Directory, dismissed: readonly string[], prompted: boolean) {
  return opensOfficerChat({
    confirmed: false,
    started: true,
    prompted,
    hasThread: false,
    panelOpen: false,
    officer: officerSeat(data, goneIds(data, dismissed)) === "present",
  });
}

describe("Skip and the first run (F54 stays: the officer opens with the scripted question, the board is just there)", () => {
  const skipped = withOfficer(crew, [], () => officer("ru", crew));

  it("the skip seats the officer without a subscription; the chat opens on it once in the page, not twice", () => {
    expect(officerSeat(skipped, [])).toBe("present");
    expect(officerOf(skipped)?.subscriptionId).toBeUndefined();
    expect(endOf(crew, [], false)).toBe("board");
    expect(firstRunOpens(skipped, [], false)).toBe(true);
    expect(firstRunOpens(skipped, [], true)).toBe(false);
  });

  it("a reload forgets what the page did, so it is remembered across reloads in the host's own storage, next to «started»", () => {
    expect(previewSrc).toMatch(/const prompted = useRef\(read\("officerPrompted"\) === true\)/);
    const opened = previewSrc.match(/prompted\.current = true;/g) ?? [];
    const kept = previewSrc.match(/save\("officerPrompted", true\);/g) ?? [];
    expect(opened.length).toBeGreaterThanOrEqual(2);
    expect(kept).toHaveLength(opened.length);
  });

  it("after a reload with the flag saved the effect opens nothing, for the skip and for a connection alike", () => {
    const { directory } = confirmSubscription(crew, account, "p", "ru");
    expect(firstRunOpens(skipped, [], true)).toBe(false);
    expect(firstRunOpens(directory, [], true)).toBe(false);
  });

  it("a connection opens the officer in finish() once; the effect then has nothing left to open", () => {
    const { directory, bind } = confirmSubscription(crew, account, "p", "ru");
    expect(endOf(directory, [], bind)).toBe("officer");
    expect(firstRunOpens(directory, [], true)).toBe(false);
  });

  it("a gone officer, dismissed or excluded, neither ends the wizard in the chat nor opens it in the effect", () => {
    const { directory, bind } = confirmSubscription(crew, account, "p", "ru", undefined, ["mira"]);
    expect(bind).toBe(false);
    expect(endOf(directory, ["mira"], bind)).toBe("board");
    expect(firstRunOpens(directory, ["mira"], false)).toBe(false);
    const listed = confirmSubscription(crew, account, "p", "ru").directory;
    const excluded = {
      ...listed,
      members: listed.members.map((m) => (m.id === "mira" ? { ...m, excluded: { at: 1, by: "captain" } } : m)),
    };
    expect(endOf(excluded, [], true)).toBe("board");
    expect(firstRunOpens(excluded, [], false)).toBe(false);
  });
});

describe("the host passes who is gone to the connection", () => {
  it("linked() hands the gone ids to confirmSubscription", () => {
    expect(previewSrc).toMatch(/confirmSubscription\(withNewcomer\(crew, pending\), pending\.account, profileId, language, pending\.target, gone\)/);
  });
});
