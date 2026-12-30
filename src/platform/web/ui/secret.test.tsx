import { expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { SecretForm } from "#controls";
import { submitSecret } from "./secret";

it("the field is a password field that the browser does not remember, and the button waits for a value", () => {
  const html = renderToStaticMarkup(<SecretForm label="Token" hint="Stored privately" submit="Connect" onSubmit={() => {}} />);
  expect(html).toContain('type="password"');
  expect(html).toMatch(/autocomplete="off"/i);
  expect(html).toContain("Stored privately");
  expect(html).toMatch(/<button[^>]*disabled=""[^>]*>Connect/);
});

it("the button stays off while the caller says so", () => {
  const html = renderToStaticMarkup(<SecretForm label="Token" submit="Connect" disabled onSubmit={() => {}} />);
  expect(html).toMatch(/<button[^>]*disabled=""/);
});

it("the field is emptied before the value is handed over, and an empty value is not handed over", () => {
  const log: string[] = [];
  const clear = () => log.push("clear");
  expect(submitSecret("  xoxb-synthetic  ", clear, (v) => log.push(`submit:${v}`))).toBe(true);
  expect(log).toEqual(["clear", "submit:xoxb-synthetic"]);
  expect(submitSecret("   ", clear, () => log.push("never"))).toBe(false);
  expect(log).toHaveLength(2);
});
