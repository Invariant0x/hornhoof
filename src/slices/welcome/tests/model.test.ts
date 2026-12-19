import { describe, expect, it } from "vitest";
import { parseShip, parseWelcome, validName } from "../ui/web/model";

describe("validName", () => {
  it("принимает корректные названия", () => {
    expect(validName("Киль")).toBe(true);
    expect(validName("Ab")).toBe(true);
    expect(validName("Морской волк-2")).toBe(true);
    expect(validName("  Киль  ")).toBe(true);
    expect(validName("42")).toBe(true);
    expect(validName("a".repeat(32))).toBe(true);
  });

  it("отклоняет слишком короткие и длинные", () => {
    expect(validName("")).toBe(false);
    expect(validName("К")).toBe(false);
    expect(validName("  К  ")).toBe(false);
    expect(validName("a".repeat(33))).toBe(false);
  });

  it("отклоняет недопустимые символы", () => {
    expect(validName("Киль!")).toBe(false);
    expect(validName("Ки\tль")).toBe(false);
    expect(validName("Ки_ль")).toBe(false);
  });

  it("требует хотя бы одну букву или цифру", () => {
    expect(validName("--")).toBe(false);
    expect(validName("- -")).toBe(false);
    expect(validName("   ")).toBe(false);
  });
});

describe("parseShip", () => {
  it("разбирает корабль и обрезает пробелы", () => {
    expect(parseShip({ name: " Киль " })).toEqual({ name: "Киль" });
  });

  it("игнорирует старые лишние поля и не возвращает денежных", () => {
    const ship = parseShip({ name: "Киль", credits: 100, balance: 5 });
    expect(ship).toEqual({ name: "Киль" });
    expect(Object.keys(ship)).toEqual(["name"]);
  });

  it("бросает ошибку на некорректных данных", () => {
    expect(() => parseShip(null)).toThrow();
    expect(() => parseShip("Киль")).toThrow();
    expect(() => parseShip({})).toThrow();
    expect(() => parseShip({ name: 5 })).toThrow();
    expect(() => parseShip({ name: "!" })).toThrow();
  });
});

describe("parseWelcome", () => {
  it("разбирает new", () => {
    expect(parseWelcome({ status: "new" })).toEqual({ status: "new" });
  });

  it("разбирает ready", () => {
    expect(parseWelcome({ status: "ready", ship: { name: "Киль" } })).toEqual({
      status: "ready",
      ship: { name: "Киль" },
    });
  });

  it("игнорирует лишние поля, в том числе денежные", () => {
    const w = parseWelcome({
      status: "ready",
      credits: 10,
      ship: { name: "Киль", credits: 1 },
    });
    expect(w).toEqual({ status: "ready", ship: { name: "Киль" } });
    expect(parseWelcome({ status: "new", credits: 3 })).toEqual({
      status: "new",
    });
  });

  it("бросает ошибку на некорректных данных", () => {
    expect(() => parseWelcome(undefined)).toThrow();
    expect(() => parseWelcome([])).toThrow();
    expect(() => parseWelcome({ status: "other" })).toThrow();
    expect(() => parseWelcome({ status: "ready" })).toThrow();
    expect(() => parseWelcome({ status: "ready", ship: { name: "" } })).toThrow();
  });
});
