// F08 · the message field is as high as its text in every browser: none is asked to size it by itself.
import { expect, test } from "vitest";
import { fit } from "../ui/web/Entry";

test("the field takes the height of its text and its frame, and holds its place while it is measured", () => {
  const held: string[] = [];
  const style = { height: "", marginBottom: "" };
  const field = {
    style,
    offsetHeight: 124,
    clientHeight: 100,
    get scrollHeight() {
      held.push(style.height + " " + style.marginBottom);
      return 40;
    },
  };
  fit(field);
  expect(held).toEqual(["auto 124px"]);
  expect(style).toEqual({ height: "64px", marginBottom: "" });
});
