import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import View, { checkWatch, getWatch, parseWatch, type Issue, type Watch } from "../ui/web/view";

afterEach(() => {
  vi.unstubAllGlobals();
});

const SAMPLE_ACTIVE_ISSUE: Issue = {
  id: "agent-silent:dev-1",
  kind: "agent_silent",
  source: "agent",
  subject: "dev-1",
  state: "working",
  status: "active",
  since: 1_734_349_400_000,
  firstSeenAt: 1_734_350_000_000,
  lastSeenAt: 1_734_350_000_000,
  lastFaultAt: 1_734_350_000_000,
  lastConfirmedProgress: 1_734_349_400_000,
  occurrences: 2,
  observationLost: true,
  taskIds: ["task-73"],
  recovery: {
    status: "unverified",
    action: "inspect_and_nudge",
    autoAllowed: false,
    paidRepeatBlocked: true,
    manualRequired: false,
  },
  escalation: {
    level: "manager",
    step: 2,
    target: "lead-eng",
  },
};

const SAMPLE_RECOVERED_ISSUE: Issue = {
  id: "terminal-closed:dev-1",
  kind: "terminal_closed",
  source: "terminal",
  subject: "dev-1",
  state: "offline",
  status: "recovered",
  since: 1_734_340_000_000,
  firstSeenAt: 1_734_340_500_000,
  lastSeenAt: 1_734_341_000_000,
  lastFaultAt: 1_734_340_000_000,
  occurrences: 1,
  observationLost: false,
  taskIds: [],
  recovery: {
    status: "verified",
    action: "reopen_terminal",
    autoAllowed: false,
    paidRepeatBlocked: true,
    manualRequired: false,
    verifiedAt: 1_734_340_900_000,
  },
  escalation: {
    level: "operator",
    step: 1,
    target: "ops-agent-9",
  },
};

const SAMPLE_WATCH: Watch = {
  hired: true,
  operatorId: "ops-agent-9",
  status: "escalated",
  timeoutMs: 600_000,
  lastCheck: 1_734_350_000_000,
  nextCheck: 1_734_350_600_000,
  lastConfirmedProgress: 1_734_349_400_000,
  issues: [SAMPLE_ACTIVE_ISSUE],
  history: [SAMPLE_RECOVERED_ISSUE],
};

describe("operations client", () => {
  it("fetches and parses watch state via getWatch(signal?)", async () => {
    const fetchMock = vi.fn(async () =>
      new Response(JSON.stringify(SAMPLE_WATCH), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      }),
    );
    vi.stubGlobal("fetch", fetchMock);

    const controller = new AbortController();
    const result = await getWatch(controller.signal);

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const firstCall = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(firstCall[0]).toBe("/api/workspace/operations");
    expect(firstCall[1].signal).toBe(controller.signal);
    expect(result.operatorId).toBe("ops-agent-9");
    expect(result.lastCheck).toBe(SAMPLE_WATCH.lastCheck);
    expect(result.nextCheck).toBe(SAMPLE_WATCH.nextCheck);
    expect(result.issues).toHaveLength(1);
    expect(result.history).toHaveLength(1);
  });

  it("triggers manual inspection via POST /check", async () => {
    const fetchMock = vi.fn(async () =>
      new Response(
        JSON.stringify({
          hired: true,
          operatorId: "ops-agent-9",
          status: "ok",
          timeoutMs: 600_000,
          lastCheck: 1_734_350_100_000,
          nextCheck: 1_734_350_700_000,
          issues: [],
          history: [],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );
    vi.stubGlobal("fetch", fetchMock);

    const result = await checkWatch(undefined, { memberId: "ops-agent-9" });
    const firstCall = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(firstCall[0]).toBe("/api/workspace/operations/check");
    expect(firstCall[1].method).toBe("POST");
    expect(firstCall[1].body).toBe(JSON.stringify({ memberId: "ops-agent-9" }));
    expect(result.issues).toEqual([]);
  });

  it("rejects malformed API payloads", () => {
    expect(() => parseWatch(null)).toThrow();
    expect(() => parseWatch({ issues: "bad" })).toThrow();
    expect(() => parseWatch({ issues: [{ id: "x", kind: "unknown" }] })).toThrow();
  });
});

describe("operations owner panel", () => {
  it("renders localized compact panel with issues, escalation, policy and ask-for-help action", () => {
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View paused initialWatch={SAMPLE_WATCH} onTalk={() => {}} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Операционный контроль");
    expect(ruHtml).toContain("Проверить сейчас");
    expect(ruHtml).toContain("Попросить помощи");
    expect(ruHtml).toContain("Дежурный");
    expect(ruHtml).toContain("Агент без прогресса");
    expect(ruHtml).toContain("Руководитель");
    expect(ruHtml).not.toContain("ops-agent-9");
    expect(ruHtml).not.toContain("lead-eng");
    expect(ruHtml).not.toContain("dev-1");
    expect(ruHtml).toContain("Автоповтор платных запросов и автоподтверждение отключены.");
    expect(ruHtml).toContain("Подтверждённые восстановления");

    const enHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View paused initialWatch={SAMPLE_WATCH} onTalk={() => {}} />
      </LocaleProvider>,
    );
    expect(enHtml).toContain("Operations watch");
    expect(enHtml).toContain("Check now");
    expect(enHtml).toContain("Ask for help");
    expect(enHtml).toContain("Agent unresponsive");
    expect(enHtml).toContain("Operator");
    expect(enHtml).toContain("Manager");
  });

  it("maps directory names for crew, first officer, subscriptions and computers across active and historical issues", () => {
    const directory: Directory = {
      members: [
        { id: "mira", name: "Hugo", role: "First officer", kind: "agent" },
        { id: "ops-agent-9", name: "Вера", role: "Operations", kind: "agent", department: "Ops" },
        { id: "dev-1", name: "Alex", role: "Developer", kind: "agent", department: "Backend" },
        { id: "dev-2", name: "Alex", role: "QA", kind: "agent", department: "Quality" },
      ],
      machines: [
        { id: "mac-local", name: "MacBook Pro", platform: "macOS", online: true },
        { id: "mach_ed25519_9f8e7d6c5b4a3210", name: "Mac Studio", platform: "macOS", online: false },
      ],
      subscriptions: [
        {
          id: "sub-mac-1",
          profileId: "prof_mac1_aaa111",
          name: "Claude Pro",
          provider: "Claude",
          ownerId: "mira",
          machineId: "mac-local",
          enabled: true,
        },
        {
          id: "sub-mac-2",
          profileId: "prof_mac2_bbb222",
          name: "Claude Pro",
          provider: "Claude",
          ownerId: "mira",
          machineId: "mach_ed25519_9f8e7d6c5b4a3210",
          enabled: false,
        },
      ],
    };
    const watch: Watch = {
      ...SAMPLE_WATCH,
      issues: [
        {
          ...SAMPLE_ACTIVE_ISSUE,
          escalation: { level: "manager", step: 2, target: "mira" },
        },
        {
          ...SAMPLE_ACTIVE_ISSUE,
          id: "sub-signin:prof_mac2_bbb222",
          kind: "sign_in_required",
          source: "subscription",
          subject: "prof_mac2_bbb222",
          taskIds: ["550e8400-e29b-41d4-a716-446655440000"],
          escalation: { level: "owner", step: 1, target: "owner" },
        },
        {
          ...SAMPLE_ACTIVE_ISSUE,
          id: "phone:opaque",
          kind: "phone_offline",
          source: "phone",
          subject: "550e8400-e29b-41d4-a716-446655440000",
          taskIds: [],
          escalation: { level: "manager", step: 2, target: "550e8400-e29b-41d4-a716-446655440000" },
        },
      ],
      history: [
        {
          ...SAMPLE_RECOVERED_ISSUE,
          subject: "mira",
        },
        {
          ...SAMPLE_RECOVERED_ISSUE,
          id: "machine:mach_ed25519_9f8e7d6c5b4a3210",
          kind: "machine_offline",
          source: "machine",
          subject: "mach_ed25519_9f8e7d6c5b4a3210",
        },
      ],
    };

    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View paused initialWatch={watch} directory={directory} onTalk={() => {}} />
      </LocaleProvider>,
    );
    const text = html.replace(/<[^>]+>/g, "");

    expect(text).toContain("Вера");
    expect(text).toContain("Объект: Alex (Backend)");
    expect(text).toContain("Руководитель · Hugo");
    expect(text).toContain("Объект: Подписка · Claude Pro (Mac Studio)");
    expect(text).toContain("Объект: Телефон");
    expect(text).toContain("Терминал закрыт · Hugo");
    expect(text).toContain("Машина не в сети · Mac Studio");
    expect(html).not.toContain("mira");
    expect(html).not.toContain("ops-agent-9");
    expect(html).not.toContain("prof_mac2_bbb222");
    expect(html).not.toContain("mach_ed25519_9f8e7d6c5b4a3210");
    expect(html).not.toContain("550e8400-e29b-41d4-a716-446655440000");
  });

  it("renders not-hired state with disabled actions and no fake status", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View
          paused
          initialWatch={{
            hired: false,
            status: "not_hired",
            timeoutMs: 600_000,
            issues: [],
            history: [],
          }}
        />
      </LocaleProvider>,
    );
    expect(html).toContain("Не нанят");
    expect(html).toContain("ops-task-watch");
    expect(html).toContain("disabled");
  });
});
