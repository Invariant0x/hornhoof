import { describe, expect, it } from "vitest";
import { validName } from "../ui/web/model";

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
