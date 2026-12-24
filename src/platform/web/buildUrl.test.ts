import { expect, it } from "vitest";
import { buildUrl } from "./api";

it("an address without a member stays as it is", () => {
  expect(buildUrl("/api/workspace/operations")).toBe("/api/workspace/operations");
  expect(buildUrl("/api/workspace/operations", "")).toBe("/api/workspace/operations");
});

it("a member is added as an encoded memberId query", () => {
  expect(buildUrl("/api/workspace/schedules", "ada")).toBe("/api/workspace/schedules?memberId=ada");
  expect(buildUrl("/api/x", "a b&c=d/é")).toBe("/api/x?memberId=a%20b%26c%3Dd%2F%C3%A9");
});
