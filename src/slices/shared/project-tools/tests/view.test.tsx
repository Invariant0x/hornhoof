import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import ProjectTools from "../ui/web/view";
import { ToolCard } from "../ui/web/ToolCard";
import { copy } from "../ui/web/copy";
import type { ProjectTool } from "../ui/web/client";

type Version = ProjectTool["versions"][number];

/** A captain's built-in version that passed its trial; `extra` says what differs. */
const version = (n: number, status: Version["status"], extra?: Partial<Version>): Version => ({
  version: n,
  createdAt: n,
  createdBy: "captain",
  initiator: "captain",
  purpose: `v${n}`,
  inputs: ["tasks"],
  permissions: ["read:tasks"],
  verificationHint: "check",
  spec: { metric: "status_counts" },
  status,
  consentRequired: false,
  addedPermissions: [],
  lastTrial: { passed: true, checkedAt: n, summary: "ok", rows: [], usedSources: ["tasks"], blockedSources: [] },
  ...extra,
});

const tool = (versions: Version[]): ProjectTool => ({
  id: "t1",
  name: "Progress",
  kind: "dashboard",
  activeVersion: 1,
  grantedPermissions: ["read:tasks"],
  createdAt: 1,
  updatedAt: 2,
  history: [],
  versions,
});

const renderCard = (shown: ProjectTool, paused = false) =>
  renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ToolCard
        tool={shown}
        revision={3}
        owner
        paused={paused}
        busy={false}
        snapshot={{ goalTitle: "", subgoals: [], tasks: [] }}
        t={copy.en}
        run={async () => {}}
        apply={() => {}}
      />
    </LocaleProvider>,
  );

test("renders localized clean sandbox state with zero preset extensions", () => {
  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ProjectTools owner />
      </LocaleProvider>,
    );
    expect(html).toContain(copy[lang].title);
    expect(html).toContain(copy[lang].empty);
    // A module is made in the chat with the first officer: the tab has no form of its own.
    expect(html).not.toContain("<form");
  }
});

test("ToolCard hides rollback for never-activated version and keeps disable/reject enabled on pause", () => {
  const shown = tool([
    version(1, "active", { activatedAt: 10 }),
    version(2, "tested", {
      initiator: "officer",
      permissions: ["read:tasks", "export:local-report"],
      consentRequired: true,
      addedPermissions: ["export:local-report"],
      lastTrial: {
        passed: false,
        checkedAt: 6,
        summary: "blocked test",
        rows: [],
        usedSources: ["tasks"],
        blockedSources: ["results"],
        truncated: true,
      },
    }),
  ]);

  const html = renderCard(shown, true);
  // P0-1: v2 was never activated -> no Roll back button for v2.
  expect(html).not.toContain(`${copy.en.rollbackBtn} → v2`);
  // P1-2: Disable tool and Reject remain enabled even when paused=true.
  expect(html).toMatch(/<button[^>]*>Disable tool<\/button>/);
  expect(html).not.toMatch(/<button[^>]*disabled[^>]*>Disable tool<\/button>/);
  expect(html).toMatch(/<button[^>]*>Reject<\/button>/);
  expect(html).not.toMatch(/<button[^>]*disabled[^>]*>Reject<\/button>/);
  // P2-3: Trial report displays blockedSources and truncated notice, and Activate stays disabled when passed=false.
  expect(html).toContain("results");
  expect(html).toContain(copy.en.trialBlocked);
  expect(html).toContain(copy.en.truncatedNote);

  const unpausedHtml = renderCard(shown);
  expect(unpausedHtml).toMatch(/<button[^>]*disabled[^>]*>Activate version<\/button>/);
});

test("ToolCard hides rollback and requires explicit consent when a version holds revoked permissions", () => {
  const html = renderCard(
    tool([
      version(1, "active", { activatedAt: 10 }),
      version(2, "rolled_back", { permissions: ["read:tasks", "export:local-report"], activatedAt: 20 }),
    ]),
  );
  // v2 holds revoked export:local-report -> Roll back button MUST be hidden and consent checkbox shown.
  expect(html).not.toContain(`${copy.en.rollbackBtn} → v2`);
  expect(html).toContain(copy.en.consentLabel);
});

test("ToolCard hides trial button for immutable versions and hides rollback for unconsented officer or rejected versions", () => {
  const html = renderCard(
    tool([
      version(1, "active", { activatedAt: 10 }),
      version(2, "disabled", { activatedAt: 20, initiator: "officer" }),
      version(3, "rolled_back", { activatedAt: 30, initiator: "officer", consentedAt: 30 }),
      version(4, "rejected", { activatedAt: 40 }),
      version(5, "draft", { lastTrial: undefined }),
      version(6, "tested"),
    ]),
  );

  // Only draft (v5) and tested (v6) should render "Test in sandbox" — exactly 2 buttons.
  const trialMatches = html.match(new RegExp(`>${copy.en.trialBtn}</button>`, "g")) ?? [];
  expect(trialMatches).toHaveLength(2);

  // v2 (officer without consentedAt) and v4 (rejected) must NOT show rollback.
  expect(html).not.toContain(`${copy.en.rollbackBtn} → v2`);
  expect(html).not.toContain(`${copy.en.rollbackBtn} → v4`);
  // v3 (officer WITH consentedAt, previously activated, trial passed, perms granted) SHOULD show rollback.
  expect(html).toContain(`${copy.en.rollbackBtn} → v3`);
});
