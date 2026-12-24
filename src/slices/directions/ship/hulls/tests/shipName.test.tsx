import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { extractErrorCode } from "../ui/web/client";
import { labels } from "../ui/web/labels";
import { finishPin, needsName, ShipNameField, startRefusal } from "../ui/web/shipName";

// The host's rule, shortened: the window itself holds none.
const checkName = (typed: string) => (typed.trim().length >= 2 ? typed.trim() : undefined);

describe("when the pin window asks for the ship's name", () => {
  const ask = (over: Partial<Parameters<typeof needsName>[0]> = {}) =>
    needsName({ finalizeRequired: true, draftName: undefined, checkName, ...over });

  test("a draft with a good name: no field", () => expect(ask({ draftName: "Keel" })).toBe(false));
  test("the goal already exists: no field", () => expect(ask({ finalizeRequired: false })).toBe(false));
  test("no name: a field", () => expect(ask()).toBe(true));
  test("a name that fails the rule: a field", () => expect(ask({ draftName: "K" })).toBe(true));
  test("no rule from the host: as before", () => expect(ask({ checkName: undefined })).toBe(false));
});

describe("finishing the pin", () => {
  const parts = () => ({
    select: vi.fn(async () => "pinned"),
    start: vi.fn(async (_state: string, _shipName?: string) => {}),
  });

  test("a bad typed name calls nothing", async () => {
    for (const pinned of [undefined, "pinned"]) {
      const { select, start } = parts();
      expect(await finishPin({ asked: true, typed: "K", checkName, pinned, select, start })).toBe("badName");
      expect(select).not.toHaveBeenCalled();
      expect(start).not.toHaveBeenCalled();
    }
  });

  test("a pinned hull is not selected again; the typed name goes to the project", async () => {
    const { select, start } = parts();
    expect(await finishPin({ asked: true, typed: " Nova ", checkName, pinned: "pinned", select, start })).toBe("done");
    expect(select).not.toHaveBeenCalled();
    expect(start).toHaveBeenCalledWith("pinned", "Nova");
  });

  test("the project refused after select, then retried: one select in all", async () => {
    const { select, start } = parts();
    const refusal = new ApiError(422, "no");
    start.mockRejectedValueOnce(refusal);
    let pinned: string | undefined;
    const run = () =>
      finishPin({ asked: true, typed: "Nova", checkName, pinned, select: async () => (pinned = await select()), start });
    expect(await run()).toEqual({ startFailed: refusal });
    expect(await run()).toBe("done");
    expect(select).toHaveBeenCalledTimes(1);
  });

  test("with no field the draft's name is used as it is", async () => {
    const { select, start } = parts();
    expect(await finishPin({ asked: false, typed: "ignored", draftName: "Keel", checkName, select, start })).toBe("done");
    expect(start).toHaveBeenCalledWith("pinned", "Keel");
  });

  test("a refused select does not reach the project", async () => {
    const { select, start } = parts();
    const refusal = new ApiError(409, "no", "revision_conflict");
    select.mockRejectedValueOnce(refusal);
    expect(await finishPin({ asked: false, typed: "", select, start })).toEqual({ selectFailed: refusal });
    expect(start).not.toHaveBeenCalled();
  });
});

describe("the reason of a refusal", () => {
  const refusal = new ApiError(422, "Проверьте имя и цель");

  test("an answer is told with its reason, whether thrown or kept as the cause", () => {
    for (const error of [refusal, new Error("Не удалось сохранить план", { cause: refusal })]) {
      const words = startRefusal(error, labels.en);
      expect(words).toBe(labels.en.pinGateRefused.replace("{reason}", "Проверьте имя и цель"));
      expect(words).not.toMatch(/connection/i);
    }
  });

  test("no answer: the connection", () => {
    expect(startRefusal(new TypeError("fetch failed"), labels.en)).toBe(labels.en.pinGateFinalizeFailed);
    expect(startRefusal(new Error("x", { cause: new TypeError("fetch failed") }), labels.en)).toMatch(/connection/i);
  });

  test("the code of the client's own error is read", () => {
    expect(extractErrorCode(new ApiError(409, "Корпус уже закреплён", "hull_already_pinned"))).toBe("hull_already_pinned");
  });
});

test("the new words exist in all three languages", () => {
  for (const key of ["shipNameLabel", "shipNameInvalid", "pinGateRefused"] as const)
    for (const words of [labels.en, labels.ru!, labels["pt-BR"]!]) expect(words[key]).toBeTruthy();
  expect(labels.ru!.pinGateRefused).toContain("{reason}");
});

test("the field is bounded, marks a bad name and closes on pause or during a request", () => {
  const field = (invalid: boolean, disabled: boolean) =>
    renderToStaticMarkup(
      <ShipNameField t={labels.en} value="K" invalid={invalid} disabled={disabled} onChange={() => {}} onSubmit={() => {}} />,
    );
  expect(field(true, false)).toContain('maxLength="32"');
  expect(field(true, false)).toContain('aria-invalid="true"');
  expect(field(false, true)).toContain("disabled");
  expect(field(false, false)).not.toContain("disabled");
  expect(field(false, false)).toContain("<form");
});
