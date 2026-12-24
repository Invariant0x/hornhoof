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
      <MemberTools member={{ id: "kai", name: "Kai", role: "Engineer", kind: "agent" }} directory={{ members: [], subscriptions: [], machines: [] }} paused={false} />
    </LocaleProvider>,
  );
  expect(html).toMatch(/^<div[^>]*role="region" aria-label="Управление агентом">/);
  const rows = html.match(/<section[^>]*><button type="button"[^>]*aria-expanded="false"/g) ?? [];
  expect(rows).toHaveLength(2);
  expect(html.indexOf("Расписание")).toBeLessThan(html.indexOf("Входящие"));
});
