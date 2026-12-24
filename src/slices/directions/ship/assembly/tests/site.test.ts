import { expect, test } from "vitest";
import { siteFor } from "../ui/web/layout";

const room = { id: 3, x: 0, y: 0, w: 1, d: 1 };

test("no placement, no site", () => {
  expect(siteFor(undefined, null, false)).toBeNull();
});

test("a placement with an issue is an invalid custom site", () => {
  const link = { start: [0, 0] as const, end: [1, 0] as const };
  const site = siteFor({ room, link, additional: [{ ...link, normal: [0, 1] as never }], issue: "overlap" }, 0.5, true)!;
  expect(site).toMatchObject({ room, from: [0, 0], to: [1, 0], progress: 0.5, reduced: true, custom: true, invalid: true });
  expect(site.additional).toHaveLength(1);
  expect(siteFor({ room, link, additional: [] }, null, false)!.invalid).toBe(false);
});
