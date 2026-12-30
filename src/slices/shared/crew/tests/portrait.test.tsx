import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Member } from "@contract";
import { Portrait, Profiles } from "../ui/web/Roster";

test("a member is drawn with the picture the host gives, not with the portrait of their own number", () => {
  const member: Member = { id: "mira", kind: "agent", name: "Rosa", role: "r", avatar: 6 };
  const drawn = (image?: string) =>
    renderToStaticMarkup(
      <Profiles.Provider value={image ? { mira: { image } } : {}}>
        <Portrait member={member} />
      </Profiles.Provider>,
    );
  expect(drawn("/scene/assets/people/f02.webp?v=1")).toContain("people/f02.webp?v=1&quot;);background-position:center");
  expect(drawn()).toContain("background-position:25% 25%");
});
