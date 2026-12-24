import { ApiError } from "#api";
import { expect, test } from "vitest";
import { inviteToken, loginTicket, message } from "../ui/web/access";

test("the invitation token and the login ticket come from the address fragment", () => {
  expect(inviteToken("#invite=abc")).toBe("abc");
  expect(inviteToken("#login=abc")).toBeUndefined();
  expect(loginTicket("#login=xyz")).toBe("xyz");
  expect(loginTicket("#invite=xyz")).toBeUndefined();
  expect(loginTicket("")).toBeUndefined();
});

test("an invitation opened at the wrong address says where to open it", () => {
  expect(message(new ApiError(421, ""), "ru")).toBe("Откройте приглашение по публичному адресу корабля.");
});
