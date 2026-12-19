import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { tr } from "../ui/web/labels";
import { Panel, validName, type Link } from "../ui/web/view";

test("validates one DNS label, never a destination or a path", () => {
  expect(validName("crew-21")).toBe(true);
  expect(validName("a".repeat(63))).toBe(true);
  for (const bad of ["", "a".repeat(64), "https://a", "-a", "a-", "a--b", "a.b", "crew/bridge"])
    expect(validName(bad)).toBe(false);
});

test("only explicit actions activate an address and a configured origin is read-only", () => {
  const submit = vi.fn();
  const render = (link: Link) =>
    renderToStaticMarkup(<Panel link={link} busy={false} issue="" submit={submit} refresh={vi.fn()} />);
  expect(render({ state: "saved", name: "orbit" })).toContain("Restore");
  expect(render({ state: "off" })).toContain("Connect");
  const html = render({ state: "configured", url: "https://workspace.example.test" });
  expect(html).toContain("workspace.example.test");
  expect(html).not.toContain("Disable");
  expect(render({ state: "unavailable", message: "Ключ не задан" })).toContain("Ключ не задан");
  expect(submit).not.toHaveBeenCalled();
});

test("a lost connection says so in every language and offers Restore and Release", () => {
  const html = renderToStaticMarkup(
    <Panel link={{ state: "lost", name: "orbit" }} busy={false} issue="" submit={vi.fn()} refresh={vi.fn()} />,
  );
  for (const word of ["Connection lost", "Press Restore", "orbit.hornhoof.org", "Restore", "Release"])
    expect(html).toContain(word);
  expect(html).not.toContain("href=");
  const lines = ["Связь потеряна", "Связь потеряна. Внешний вход закрыт. Нажмите «Восстановить»."];
  expect(lines.map((line) => tr(line, "ru"))).toEqual(lines);
  expect(lines.map((line) => tr(line, "pt-BR"))).toEqual([
    "Conexão perdida",
    "Conexão perdida. O acesso externo está fechado. Toque em Restaurar.",
  ]);
  for (const line of lines) expect(tr(line, "en")).not.toBe(line);
});
