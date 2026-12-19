import { expect, test } from "vitest";
import { inviteToken, loginTicket } from "../ui/web/access";

test("the invitation token and the login ticket come from the address fragment", () => {
  expect(inviteToken("#invite=abc")).toBe("abc");
  expect(inviteToken("#login=abc")).toBeUndefined();
  expect(loginTicket("#login=xyz")).toBe("xyz");
  expect(loginTicket("#invite=xyz")).toBeUndefined();
  expect(loginTicket("")).toBeUndefined();
});
