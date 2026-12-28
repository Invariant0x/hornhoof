import { describe, expect, it } from "vitest";
import { validName } from "../ui/web/model";

describe("validName", () => {
  it("accepts valid names", () => {
    expect(validName("Киль")).toBe(true);
    expect(validName("Ab")).toBe(true);
    expect(validName("Морской волк-2")).toBe(true);
    expect(validName("  Киль  ")).toBe(true);
    expect(validName("42")).toBe(true);
    expect(validName("a".repeat(32))).toBe(true);
  });

  it("rejects too short and too long", () => {
    expect(validName("")).toBe(false);
    expect(validName("К")).toBe(false);
    expect(validName("  К  ")).toBe(false);
    expect(validName("a".repeat(33))).toBe(false);
  });

  it("rejects forbidden characters", () => {
    expect(validName("Киль!")).toBe(false);
    expect(validName("Ки\tль")).toBe(false);
    expect(validName("Ки_ль")).toBe(false);
  });

  it("needs at least one letter or digit", () => {
    expect(validName("--")).toBe(false);
    expect(validName("- -")).toBe(false);
    expect(validName("   ")).toBe(false);
  });
});
