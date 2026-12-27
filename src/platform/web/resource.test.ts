import { expect, it } from "vitest";
import { ApiError, errorCode, runAction } from "./api";

const sinks = () => {
  const log: string[] = [];
  return {
    log,
    sinks: {
      busy: (on: boolean) => log.push(on ? "busy" : "idle"),
      error: (code: string | null) => log.push(`error:${code}`),
      reload: () => log.push("reload"),
    },
  };
};

it("errorCode gives the machine code of a failure and never a sentence", () => {
  expect(errorCode(new ApiError(409, "Данные обновлены", "owner_decision_required"))).toBe("owner_decision_required");
  expect(errorCode(new ApiError(502, "service_unavailable"))).toBe("service_unavailable");
  expect(errorCode(new ApiError(500, "Запрос отклонён. Проверьте доступ."))).toBe("failed");
  expect(errorCode(new Error("bad_response"))).toBe("bad_response");
  expect(errorCode(new Error("Something went wrong."))).toBe("failed");
  expect(errorCode("text")).toBe("failed");
  expect(errorCode(new ApiError(500, "error", "unexpected private detail"))).toBe("failed");
  expect(errorCode(new Error("expired_2"))).toBe("expired_2");
});

it("a successful action clears the error and reloads, and the answer is given back", async () => {
  const seen = sinks();
  const out = await runAction({ n: 1 }, async (api) => api.n + 1, seen.sinks);
  expect(out).toBe(2);
  expect(seen.log).toEqual(["busy", "error:null", "reload", "idle"]);
});

it("a failed action shows its code, does not reload, and gives nothing back", async () => {
  const seen = sinks();
  const out = await runAction(
    {},
    async () => {
      throw new ApiError(409, "refused", "owner_decision_required");
    },
    seen.sinks,
  );
  expect(out).toBeNull();
  expect(seen.log).toEqual(["busy", "error:owner_decision_required", "idle"]);
});
