import type { ReactElement } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { CopyButton } from "./CopyButton";

// No DOM here: the button is taken as rendered and pressed by hand.
const state = vi.hoisted(() => ({ copied: undefined as string | undefined }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: () => [state.copied, (next: string) => (state.copied = next)],
}));
afterEach(() => vi.unstubAllGlobals());

type Drawn = ReactElement<{ onClick: (event: object) => void; children: unknown[] }>;

it("says what was copied only while that value is the one shown, and reports a refused clipboard", async () => {
  const writeText = vi.fn().mockRejectedValueOnce(new Error("denied")).mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const results = vi.fn();
  const draw = (value: string) => CopyButton({ value, text: "Copy", done: "Copied", onResult: results }) as Drawn;
  const press = async () => {
    draw("one").props.onClick({ currentTarget: "button" });
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  await press();
  expect(results).toHaveBeenLastCalledWith(false, "button");
  expect(draw("one").props.children[1]).toBe("Copy");
  await press();
  expect(writeText).toHaveBeenLastCalledWith("one");
  expect(results).toHaveBeenLastCalledWith(true, "button");
  expect(draw("one").props.children[1]).toBe("Copied");
  expect(draw("two").props.children[1]).toBe("Copy");
});
