import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import View, {
  deleteSchedule,
  getSchedules,
  parseSnapshot,
  proposeScheduleIntent,
  requestForForm,
  scheduleTask,
  updateSchedule,
  type SchedulesSnapshot,
} from "../ui/web/view";

afterEach(() => {
  vi.unstubAllGlobals();
});

const SAMPLE_PLAN = {
  id: "sched-1",
  agentId: "dev-1",
  kind: "task" as const,
  order: "Verify deployment health",
  minutes: 15,
  enabled: true,
  autoManaged: false,
  running: false,
  workerConnected: true,
  profileChanged: false,
  createdAtMs: 1_734_350_000_000,
  updatedAtMs: 1_734_350_000_000,
  nextDueAtMs: 1_734_350_900_000,
  lastRunAtMs: 1_734_350_000_000,
  lastOutcome: "succeeded" as const,
  lastSummary: "All checks green",
};

const SAMPLE_SNAPSHOT: SchedulesSnapshot = {
  paused: false,
  workerConnected: true,
  canManage: true,
  serverNowMs: 1_734_350_100_000,
  staff: [
    { id: "dev-1", name: "Ada", role: "developer", hasOpsWatch: false },
    { id: "ops-1", name: "Walt", role: "ops", hasOpsWatch: true },
  ],
  plans: [
    SAMPLE_PLAN,
    {
      id: "ops-watch:ops-1",
      agentId: "ops-1",
      kind: "ops_watch",
      order: "",
      minutes: 10,
      enabled: true,
      autoManaged: true,
      running: false,
      workerConnected: true,
      profileChanged: true,
      createdAtMs: 1_734_350_000_000,
      updatedAtMs: 1_734_350_000_000,
      nextDueAtMs: 1_734_350_600_000,
      lastOutcome: "profile_changed",
      holdReason: "profile_changed",
    },
    {
      id: "sched-2",
      agentId: "dev-1",
      kind: "task",
      order: "Morning report",
      at: "09:30",
      timeZone: "America/Sao_Paulo",
      enabled: true,
      autoManaged: false,
      running: false,
      workerConnected: true,
      profileChanged: false,
      createdAtMs: 1_734_350_000_000,
      updatedAtMs: 1_734_350_000_000,
      nextDueAtMs: 1_734_438_600_000,
      lastOutcome: "unknown_completion",
      holdReason: "ambiguous_failure",
    },
  ],
  journal: [
    {
      id: "run-1",
      planId: "sched-1",
      agentId: "dev-1",
      kind: "task",
      startedAtMs: 1_734_349_990_000,
      finishedAtMs: 1_734_350_000_000,
      outcome: "succeeded",
      ambiguous: false,
      paidRetryBlocked: false,
      summary: "All checks green",
    },
  ],
};

describe("schedules client", () => {
  it("schedules interval and daily tasks via scheduleTask with requestId", async () => {
    const fetchMock = vi.fn(async () =>
      new Response(JSON.stringify({ ...SAMPLE_PLAN, deduplicated: false }), {
        status: 201,
        headers: { "Content-Type": "application/json" },
      }),
    );
    vi.stubGlobal("fetch", fetchMock);

    const created = await scheduleTask({
      agentId: "dev-1",
      order: "Verify deployment health",
      requestId: "req-42",
      minutes: 15,
    });
    expect(created.id).toBe("sched-1");
    expect(created.deduplicated).toBe(false);

    const firstCall = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(firstCall[0]).toBe("/api/workspace/schedules");
    expect(firstCall[1].method).toBe("POST");
    expect(JSON.parse(String(firstCall[1].body))).toEqual({
      agentId: "dev-1",
      order: "Verify deployment health",
      requestId: "req-42",
      minutes: 15,
    });

    await scheduleTask({
      agentId: "dev-1",
      order: "Daily brief",
      requestId: "req-43",
      at: "09:30",
      timeZone: "Europe/Moscow",
    });
    const secondCall = fetchMock.mock.calls[1] as unknown as [string, RequestInit];
    expect(JSON.parse(String(secondCall[1].body))).toEqual({
      agentId: "dev-1",
      order: "Daily brief",
      requestId: "req-43",
      at: "09:30",
      timeZone: "Europe/Moscow",
    });
  });

  it("supports getSchedules, proposeScheduleIntent, updateSchedule, deleteSchedule and rejects bad payloads", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        new Response(JSON.stringify(SAMPLE_SNAPSHOT), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ ...SAMPLE_PLAN, deduplicated: true }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ ...SAMPLE_PLAN, enabled: false }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetchMock);

    const snap = await getSchedules(undefined, { memberId: "dev-1" });
    expect(snap.plans).toHaveLength(3);
    expect((fetchMock.mock.calls[0] as unknown as [string])[0]).toBe(
      "/api/workspace/schedules?memberId=dev-1",
    );

    const intentRes = await proposeScheduleIntent({
      requestId: "i-1",
      actorId: "dev-1",
      userInstruction: "Check deploys every 15 minutes",
      order: "Verify deployment health",
      minutes: 15,
    });
    expect(intentRes.deduplicated).toBe(true);
    expect((fetchMock.mock.calls[1] as unknown as [string])[0]).toBe(
      "/api/workspace/schedules/intent",
    );

    const patched = await updateSchedule("sched-1", { enabled: false });
    expect(patched.enabled).toBe(false);

    await deleteSchedule("sched-1");
    expect((fetchMock.mock.calls[3] as unknown as [string, RequestInit])[1].method).toBe("DELETE");

    expect(() => parseSnapshot(null)).toThrow();
    expect(() => parseSnapshot({ plans: "bad", journal: [] })).toThrow();
  });
});

describe("schedules view", () => {
  it("renders localized profile view in ru, en, and pt-BR with holds, pause banner, and onTalk", () => {
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View memberId="dev-1" paused onTalk={() => {}} initialData={SAMPLE_SNAPSHOT} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Расписание");
    expect(ruHtml).toContain("Работа компании на паузе");
    expect(ruHtml).toContain("Открыть чат");
    expect(ruHtml).toContain("Дежурный осмотр");
    expect(ruHtml).toContain("Привязать к текущему профилю");
    expect(ruHtml).toContain("Подтвердить и возобновить");
    expect(ruHtml).toContain("America/Sao_Paulo");

    const enHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View memberId="dev-1" initialData={SAMPLE_SNAPSHOT} />
      </LocaleProvider>,
    );
    expect(enHtml).toContain("Schedules");
    expect(enHtml).toContain("Every 15 minutes");
    expect(enHtml).toContain("Operations watch");
    expect(enHtml).toContain("Bind to current profile");
    expect(enHtml).toContain("Confirm &amp; resume");

    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <View memberId="dev-1" initialData={SAMPLE_SNAPSHOT} />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("Agendamentos");
    expect(ptHtml).toContain("A cada 15 minutos");
    expect(ptHtml).toContain("Vigilância operacional");
  });

  it("renders disable/enable controls and profile-change rebind warning before hold tick", () => {
    const snapshot: SchedulesSnapshot = {
      ...SAMPLE_SNAPSHOT,
      plans: [
        { ...SAMPLE_PLAN, id: "sched-enabled", enabled: true },
        { ...SAMPLE_PLAN, id: "sched-disabled", enabled: false },
        {
          ...SAMPLE_PLAN,
          id: "sched-reassigned",
          enabled: true,
          profileChanged: true,
          holdReason: undefined,
        },
      ],
    };

    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View memberId="dev-1" initialData={snapshot} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Выключить");
    expect(ruHtml).toContain("Включить");
    expect(ruHtml).toContain("Выкл");
    expect(ruHtml).toContain("Привязать к текущему профилю");
    expect(ruHtml).toContain("Профиль изменился");

    const enHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View memberId="dev-1" initialData={snapshot} />
      </LocaleProvider>,
    );
    expect(enHtml).toContain("Disable");
    expect(enHtml).toContain("Enable");
    expect(enHtml).toContain("Off");
    expect(enHtml).toContain("Bind to current profile");
  });
});

it("a repeat of the same form keeps its request id and a changed form gets a new one", () => {
  let n = 0;
  const make = () => `id-${++n}`;
  const first = requestForForm(null, "form-a", make);
  expect(requestForForm(first, "form-a", make)).toBe(first);
  expect(requestForForm(first, "form-b", make).id).toBe("id-2");
  expect(requestForForm(null, "form-a", make).id).toBe("id-3");
});
