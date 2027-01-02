import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { LocaleProvider } from "#locale";
import { MemberTools } from "./MemberTools";
import memberToolsSrc from "./MemberTools.tsx?raw";

it("MemberTools draws its rows with ToolRow and the same markup as before", () => {
  expect(memberToolsSrc).not.toMatch(/function Expandable|<Expandable/);
  expect(memberToolsSrc.match(/<ToolRow\b/g)).toHaveLength(2);
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <MemberTools server member={{ id: "kai", name: "Kai", role: "Engineer", kind: "agent" }} paused={false} />
    </LocaleProvider>,
  );
  expect(html).toMatch(/^<div[^>]*role="region" aria-label="Управление агентом">/);
  const rows = html.match(/<section[^>]*><button type="button"[^>]*aria-expanded="false"/g) ?? [];
  expect(rows).toHaveLength(2);
  expect(html.indexOf("Расписание")).toBeLessThan(html.indexOf("Входящие"));
});

it("the closed Schedules row says how many timers the agent has, and nothing at none or when unread", () => {
  const row = (unread: string[], memberId = "kai") => {
    const plan = { id: "p", agentId: "kai", order: "", enabled: true, workerConnected: true, profileChanged: false, nextDueAtMs: 1 };
    const own = ["a", "b", "c", "d"].map((id) => ({ id, agentId: "kai", text: id }));
    const timers = { data: { workerConnected: true, plans: [plan], own, unread }, reread: () => {} };
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <MemberTools server member={{ id: memberId, name: "Kai", role: "Engineer", kind: "agent" }} paused={false} timers={timers} />
      </LocaleProvider>,
    );
    return html.slice(html.indexOf("Расписание"), html.indexOf("Входящие"));
  };
  expect(row([])).toMatch(/>5</);
  expect(row(["kai"])).not.toMatch(/>\d+</);
  expect(row([], "mira")).not.toMatch(/>\d+</);
});
