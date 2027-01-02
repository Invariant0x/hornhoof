import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import type { Connection, Directory } from "@contract";
import { Reserve } from "../ui/web/CapControl";

const sub = (id: string, provider: string, machineId: string) =>
  ({ id, name: provider, provider, machineId, ownerId: "captain", profileId: id, enabled: true }) as Connection;
const shown = (subscriptions: Connection[]) => {
  const data = { members: [], subscriptions, machines: [{ id: "local", name: "Server" }, { id: "mac", name: "Mac" }] } as unknown as Directory;
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Reserve data={data} subscription={subscriptions[0]!} locked={false} choose={() => {}} />
    </LocaleProvider>,
  );
};

test("a subscription alone on its computer says so instead of a list with nothing in it", () => {
  const alone = shown([sub("a", "Claude", "mac"), sub("b", "Codex", "local")]);
  expect(alone).toContain("No other subscription on the same computer.");
  expect(alone).not.toContain("None");
  expect(shown([sub("a", "Claude", "mac"), sub("b", "Codex", "mac")])).toContain("None");
});
