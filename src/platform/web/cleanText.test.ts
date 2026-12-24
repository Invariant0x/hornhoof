import { expect, it } from "vitest";
import { cleanText } from "./api";

it("drops control characters and blank edges, keeps tabs and lines", () => {
  expect(cleanText(" a\u0000\u007f\tb\r\nc\rd \n")).toBe("a\tb\nc\nd");
  expect(cleanText("\u0007 ")).toBe("");
});
