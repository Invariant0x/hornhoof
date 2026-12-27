import { ApiError } from "#api";
import { expect, test } from "vitest";
import { inviteToken, loginTicket, problem } from "../ui/web/access";
import { copy } from "../ui/web/copy";

test("the invitation token and the login ticket come from the address fragment", () => {
  expect(inviteToken("#invite=abc")).toBe("abc");
  expect(inviteToken("#login=abc")).toBeUndefined();
  expect(loginTicket("#login=xyz")).toBe("xyz");
  expect(loginTicket("#email=xyz")).toBe("xyz");
  expect(loginTicket("#invite=xyz")).toBeUndefined();
  expect(loginTicket("")).toBeUndefined();
});

test("an invitation opened at the wrong address says where to open it", () => {
  expect(copy.ru[problem(new ApiError(421, ""))]).toBe("Откройте приглашение по публичному адресу корабля.");
});

test("an invitation pressed after another window signed in says to sign out first", () => {
  expect(problem(new ApiError(409, "", "signed_in"), "accept")).toBe("leaveToAccept");
});
