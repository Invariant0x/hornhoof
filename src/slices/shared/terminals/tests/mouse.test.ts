import { expect, test } from "vitest";
import { mouseFree } from "../ui/web/text";

const on = (...n: number[]) => `\x1b[?${n.join(";")}h`;
const off = (...n: number[]) => `\x1b[?${n.join(";")}l`;

test("F66: a CLI that asks for the mouse does not take the wheel and the selection from the mirror", () => {
  const free = mouseFree();
  // Tracking and its encodings are dropped, every other mode stays.
  expect(free(on(1000) + on(1006) + on(1002) + on(1003) + on(1015) + on(1016) + on(1005) + on(9))).toBe("");
  expect(free(off(1000) + off(1006))).toBe("");
  expect(free("a" + on(1049) + on(25) + "b" + on(2004) + on(1004))).toBe("a" + on(1049) + on(25) + "b" + on(2004) + on(1004));
  // A mixed request keeps the other modes in the same order.
  expect(free(on(25, 1000, 1006, 2004))).toBe(on(25, 2004));
  expect(free(off(1006, 1049))).toBe(off(1049));
  // Text, colours, Cyrillic and the sequences that only look alike pass untouched.
  const plain = "\x1b[38;5;208mПривет\x1b[0m \x1b[?25l \x1b[1000H \x1b[?1000;1m \x1b[?1000$p";
  expect(free(plain)).toBe(plain);
});

test("F66: a mouse request split between two reads is still dropped, and nothing is held back that is not an escape", () => {
  const free = mouseFree();
  expect(free("x\x1b[?10")).toBe("x");
  expect(free("00h" + "y")).toBe("y");
  expect(free("\x1b")).toBe("");
  expect(free("[?1006lz")).toBe("z");
  expect(free("\x1b[?2004")).toBe("");
  expect(free("hq")).toBe("\x1b[?2004hq");
  // A lone escape followed by text is not a mode request.
  expect(free("\x1b")).toBe("");
  expect(free("7")).toBe("\x1b7");
  // A reset forgets the held part.
  const again = mouseFree();
  again("\x1b[?10");
  again.reset();
  expect(again("00hok")).toBe("00hok");
});
