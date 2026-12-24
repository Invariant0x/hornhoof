import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { parseOverview } from "../ui/web/client";
import { connectorFor } from "../ui/web/connector";
import { words } from "../ui/web/copy";

const open = () => {};
const working = parseOverview({ ready: true, status: "running", bot: { username: "hornbot" } });
const linked = parseOverview({ ready: true, status: "running", bot: { username: "hornbot" }, linked: true });

test("there is no connector until the integration works", () => {
  expect(connectorFor(undefined, open)).toBeUndefined();
  expect(connectorFor({ ...working, ready: false }, open)).toBeUndefined();
  expect(connectorFor({ ...working, bot: null }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "idle" }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "token_revoked" }, open)).toBeUndefined();
});

test("the connector follows the viewer's link and the bot's faults, and the logo is decorative", () => {
  const ready = connectorFor(working, open);
  expect(ready?.id).toBe("telegram");
  expect(ready?.state).toBe("ready");
  expect(ready?.open).toBe(open);
  expect(connectorFor(linked, open)?.state).toBe("linked");
  expect(connectorFor({ ...working, status: "telegram_unreachable" }, open)?.state).toBe("error");
  expect(connectorFor({ ...working, status: "bot_taken" }, open)?.state).toBe("error");
  for (const copy of Object.values(words)) expect(copy.title).toBe("Telegram");
  const Mark = ready?.Logo;
  expect(Mark && renderToStaticMarkup(<Mark />)).toContain('aria-hidden="true"');
});

const admin = {
  tokenStored: false,
  people: {},
  groups: [],
  lacking: null,
  stuck: { incoming: 0, outgoing: 0 },
  conversations: [],
};
const unset = { ready: true, status: "idle", bot: null };

test("the local owner always has the connector: setup until the bot works, then as before", () => {
  const owner = parseOverview({ ...unset, admin });
  const setup = connectorFor(owner, open);
  expect(setup?.state).toBe("setup");
  expect(setup?.open).toBe(open);
  expect(setup?.label).toBe(words.en.connectSetup);
  expect(connectorFor({ ...owner, ready: false }, open)?.state).toBe("setup");
  const revoked = parseOverview({ ...unset, status: "token_revoked", bot: { username: "hornbot" }, admin: { ...admin, tokenStored: true } });
  expect(connectorFor(revoked, open)?.state).toBe("setup");
  const working = parseOverview({ ...unset, status: "running", bot: { username: "hornbot" }, admin: { ...admin, tokenStored: true } });
  expect(connectorFor(working, open)?.state).toBe("ready");
  expect(connectorFor(working, open)?.label).toBe("Telegram");
  for (const copy of Object.values(words)) expect(copy.connectSetup).toMatch(/Telegram/);
  expect(new Set(Object.values(words).map((copy) => copy.connectSetup)).size).toBe(3);
});

test("someone who is not the owner gets no connector while the bot does not work", () => {
  expect(connectorFor(parseOverview(unset), open)).toBeUndefined();
  expect(connectorFor(parseOverview({ ...unset, status: "token_revoked", bot: { username: "hornbot" } }), open)).toBeUndefined();
});
