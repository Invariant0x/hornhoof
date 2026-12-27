import { expect, test } from "vitest";
import { isValidElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { ConsentDialog } from "../ui/web/ConsentDialog";

const directory = {
  members: [{ id: "a", name: "Ada" }, { id: "b", name: "Boris" }], machines: [], subscriptions: [],
} as unknown as Directory;

// F74: a schedule one agent proposes for another is confirmed by whoever sees whose it will be.
test("a schedule for a colleague names the colleague, one's own does not repeat the name", () => {
  const text = (targetId?: string) => {
    let body: ReactNode;
    const Probe = () => {
      const window = ConsentDialog({
        proposal: { kind: "schedule", id: "r1", actorId: "a", targetId, userInstruction: "x", order: "check the build", minutes: 60 },
        directory, paused: false, busy: false, error: "", onCancel: () => {}, onConfirm: () => {},
      });
      body = isValidElement<{ children: ReactNode }>(window) ? window.props.children : null;
      return <>{body}</>;
    };
    return renderToStaticMarkup(<LocaleProvider initial="en"><Probe /></LocaleProvider>);
  };
  expect(text("b")).toMatch(/Recipient: <strong>Boris/);
  expect(text("a")).not.toContain("Recipient");
  expect(text()).not.toContain("Recipient");
});
