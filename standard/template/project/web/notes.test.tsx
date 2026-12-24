import { expect, test } from "vitest";
import { addNote } from "../logic/notes";

test("a blank note is not added", () => {
  expect(addNote([], "   ")).toEqual([]);
});

test("a note is added with the next id", () => {
  expect(addNote([{ id: "n1", text: "a" }], " b ")).toEqual([{ id: "n1", text: "a" }, { id: "n2", text: "b" }]);
});
