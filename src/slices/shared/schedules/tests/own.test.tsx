import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { deleteOwn, getSchedules, type SchedulesSnapshot } from "../ui/web/client";
import { timerLines, timersOf } from "../ui/web/next";

afterEach(() => vi.unstubAllGlobals());

const at = (day: number, hour: number, minute: number) => new Date(2027, 0, day, hour, minute).getTime();
const own = (id: string, agentId: string, more: object = {}) => ({ id, agentId, text: "Look at the build", ...more });
const empty = { workerConnected: true, plans: [] };
const shown = (data: SchedulesSnapshot, language: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <View memberId="dev-1" initialData={empty} own={data.own} unread={!!data.unread?.length} />
    </LocaleProvider>,
  );

describe("F74: the timers an agent set by its core", () => {
  const snapshot: SchedulesSnapshot = {
    workerConnected: true,
    plans: [],
    own: [
      own("a1", "dev-1", { dueAt: at(2, 6, 0) / 1000, schedule: { kind: "daily", local_time: "06:00", timezone: "UTC" } }),
      own("a2", "dev-1", { dueAt: at(2, 7, 0) / 1000, schedule: { kind: "interval", every_seconds: 7200 } }),
      own("a3", "dev-1"),
    ],
    unread: [],
  };

  it("stand beside the captain's: what, how often, when next and who set them", () => {
    const html = shown(snapshot);
    for (const words of ["Daily 06:00 (UTC)", "Every 120 minutes", "When an event comes", "Look at the build", "Set by the agent", "Next:", "Remove"])
      expect(html).toContain(words);
    expect(html).not.toContain("No timers.");
    expect(shown(snapshot, "ru")).toContain("Поставил агент");
    expect(shown(snapshot, "pt-BR")).toContain("Criado pelo agente");
  });

  it("are not called none while a computer is away", () => {
    const html = shown({ workerConnected: true, plans: [], own: [], unread: ["dev-1"] }, "ru");
    expect(html).toContain("Таймеры самого агента сейчас не прочитать.");
    expect(html).not.toContain("Таймеров нет.");
  });

  it("are dropped at their agent", async () => {
    const fetchMock = vi.fn(async () => new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetchMock);
    await deleteOwn("dev-1", "a1");
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect([url, init.method]).toEqual(["/api/shared/schedules/own/dev-1/a1", "DELETE"]);
  });
});

describe("F74: the nearest time on a member's card", () => {
  const plan = { id: "p", order: "", enabled: true, workerConnected: true, profileChanged: false };
  const lines = timerLines(
    {
      workerConnected: true,
      plans: [
        { ...plan, agentId: "dev-1", nextDueAtMs: at(1, 18, 0) },
        { ...plan, agentId: "off", nextDueAtMs: at(1, 13, 0), enabled: false },
        { ...plan, agentId: "later", nextDueAtMs: at(2, 9, 5) },
      ],
      own: [own("a1", "dev-1", { dueAt: at(1, 14, 30) / 1000 }), own("a2", "waits")],
      unread: ["far-1", "later"],
    },
    "en",
    "no link",
    at(1, 12, 0),
  );

  it("is the nearest of both kinds, with the date when it is not today", () => {
    expect(lines["dev-1"]).toMatch(/^0?2:30\sPM$/);
    expect(lines.later).toMatch(/Jan 2.*9:05/);
  });

  it("says that it cannot be read, and nothing for who has no time", () => {
    expect(lines["far-1"]).toBe("no link");
    expect(lines.off).toBeUndefined();
    expect(lines.waits).toBeUndefined();
  });
});

describe("F74: the number beside the closed Schedules row", () => {
  const plan = { id: "p", order: "", enabled: false, workerConnected: true, profileChanged: false, nextDueAtMs: 1 };
  const answer: SchedulesSnapshot = {
    workerConnected: true,
    plans: [{ ...plan, agentId: "dev-1" }, { ...plan, agentId: "far-1" }],
    own: [own("a1", "dev-1"), own("a2", "dev-1"), own("a3", "ops-1")],
    unread: ["far-1"],
  };

  it("counts both kinds of one agent from the one answer", () => {
    expect(timersOf(answer, "dev-1").count).toBe(3);
    expect(timersOf(answer, "ops-1").own.map((one) => one.id)).toEqual(["a3"]);
    expect(timersOf(undefined, "dev-1").count).toBe(0);
  });

  it("gives no number when not all of them are known", () => {
    expect(timersOf(answer, "far-1")).toMatchObject({ unread: true, count: 0 });
  });

  it("are asked for without a member: the server refuses an empty one", async () => {
    const asked: string[] = [];
    vi.stubGlobal("fetch", async (url: string) => (asked.push(url), Response.json(empty)));
    await getSchedules();
    await getSchedules("dev-1");
    expect(asked).toEqual(["/api/shared/schedules", "/api/shared/schedules?memberId=dev-1"]);
  });
});
